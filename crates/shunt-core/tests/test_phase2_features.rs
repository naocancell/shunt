mod common;

use common::TestRepoFixture;
use git2::Signature;
use shunt_core::git::conflict::{abort_operation, get_conflict_content, resolve_conflict};
use shunt_core::git::diff_generator::{get_commit_file_diff, get_file_diff_with_options};
use shunt_core::git::error::GitErrorCode;
use shunt_core::git::graph_builder::{
    get_commit_details_with_options, get_commit_history_with_options, CommitHistoryQuery,
};
use shunt_core::git::operations::{
    checkout_commit, cherry_pick_commit, create_tag, delete_tag, list_tags, reset_to_commit,
    revert_commit,
};
use shunt_core::git::remote_and_branch::{
    checkout_branch, create_branch_with_options, merge_branch, rename_branch, stash_apply,
    stash_drop, stash_list_detailed, stash_save, stash_show_files,
};
use shunt_core::git::repo_manager::{get_branches, open_repository};
use shunt_core::git::staging_engine::{
    commit_with_options, discard_changes, discard_hunk, stage_all, stage_files, stage_hunk,
    unstage_files, unstage_hunk,
};
use shunt_core::git::status_tracker::get_status;
use shunt_core::git::types::{
    ConflictStrategy, DiffLineType, FileDeltaStatus, RepoState, ResetMode,
};

/// 1. `.git` 元数据目录绝对保护（防止 discard_changes/stage_files 抹除仓库元数据）
#[test]
fn test_dot_git_directory_protection() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();
    fixture.write_file("a.txt", "hello\n");
    fixture.commit_all("init");

    for attack in &[".git", ".GIT", ".git/HEAD", ".git/config", "nested/.git/index"] {
        let err_d = discard_changes(&repo_path, &[(*attack).to_string()]).unwrap_err();
        assert_eq!(err_d.code, GitErrorCode::InvalidPath);

        let err_s = stage_files(&repo_path, &[(*attack).to_string()]).unwrap_err();
        assert_eq!(err_s.code, GitErrorCode::InvalidPath);
    }

    // 确认 .git 目录与 HEAD 毫发无损
    assert!(fixture.temp_dir.path().join(".git").join("HEAD").exists());
}

/// 2. 目录路径安全展开：stage/unstage 目录，且 discard 目录绝不误删已跟踪文件
#[test]
fn test_directory_level_stage_unstage_and_safe_discard() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    fixture.write_file("src/mod_a.rs", "fn a() {}\n");
    fixture.write_file("src/sub/mod_b.rs", "fn b() {}\n");
    fixture.commit_all("initial src files");

    // 在 src/ 下修改已跟踪文件并新增未跟踪文件
    fixture.write_file("src/mod_a.rs", "fn a() { println!(\"changed\"); }\n");
    fixture.write_file("src/sub/untracked.rs", "fn u() {}\n");

    // 传入目录路径 "src" 执行 stage_files
    let st_staged = stage_files(&repo_path, &["src".to_string()]).unwrap();
    assert_eq!(st_staged.staged.len(), 2);
    assert!(st_staged.unstaged.is_empty());
    assert!(st_staged.untracked.is_empty());

    // 传入目录路径 "src" 执行 unstage_files
    let st_unstaged = unstage_files(&repo_path, &["src".to_string()]).unwrap();
    assert!(st_unstaged.staged.is_empty());
    assert_eq!(st_unstaged.unstaged.len(), 1);
    assert_eq!(st_unstaged.untracked.len(), 1);

    // 传入目录路径 "src" 执行 discard_changes：必须还原已跟踪文件、删除未跟踪文件，绝不删掉已跟踪文件本身！
    let st_after_discard = discard_changes(&repo_path, &["src".to_string()]).unwrap();
    assert!(st_after_discard.is_clean);
    assert_eq!(
        fixture.read_file("src/mod_a.rs").replace("\r\n", "\n"),
        "fn a() {}\n"
    );
    assert_eq!(
        fixture.read_file("src/sub/mod_b.rs").replace("\r\n", "\n"),
        "fn b() {}\n"
    );
    assert!(!fixture.temp_dir.path().join("src/sub/untracked.rs").exists());
}

/// 3. 未跟踪文件 Diff、特殊通配符路径 `[id].tsx` 与大 Diff 截断保护
#[test]
fn test_untracked_special_path_and_diff_truncation() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 含通配符 [] 的未跟踪文件
    fixture.write_file("pages/[id].tsx", "export default function Page() {\n  return 1;\n}\n");
    let diff = get_file_diff_with_options(&repo_path, "pages/[id].tsx", false, false, false).unwrap();
    assert!(!diff.is_binary);
    assert_eq!(diff.additions, 3, "未跟踪文本文件应展示完整新增行");
    assert!(!diff.hunks.is_empty());
    assert!(diff.hunks[0]
        .lines
        .iter()
        .any(|l| l.line_type == DiffLineType::Addition && l.content.contains("Page")));

    // 超大文本文件触发 5000 行截断保护，force_full=true 可绕过
    let big_content: String = (0..5200).map(|i| format!("line number {}\n", i)).collect();
    fixture.write_file("huge.txt", &big_content);
    let truncated = get_file_diff_with_options(&repo_path, "huge.txt", false, false, false).unwrap();
    assert!(truncated.is_truncated, "超过 5000 行应触发截断");
    assert_eq!(truncated.total_lines, 5200);
    let emitted_truncated: usize = truncated.hunks.iter().map(|h| h.lines.len()).sum();
    assert_eq!(emitted_truncated, 5000);

    let full = get_file_diff_with_options(&repo_path, "huge.txt", false, false, true).unwrap();
    assert!(!full.is_truncated, "force_full=true 时不应截断");
    let emitted_full: usize = full.hunks.iter().map(|h| h.lines.len()).sum();
    assert_eq!(emitted_full, 5200);
}

/// 4. 附注标签徽章（P1-3）、Tag 增删查、远端分支入图、搜索/分支/路径过滤与历史单文件 Diff
#[test]
fn test_annotated_tag_graph_filters_and_commit_file_diff() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    fixture.write_file("alpha.txt", "line 1\n");
    let c1 = fixture.commit_all("feat: add alpha");

    fixture.write_file("alpha.txt", "line 1\nline 2\n");
    fixture.write_file("beta.txt", "beta\n");
    let c2 = fixture.commit_all("fix: update alpha and add beta");

    // 创建轻量标签与附注标签
    let t1 = create_tag(&repo_path, "v1.0.0", Some(&c1.to_string()), Some("Release v1.0.0")).unwrap();
    assert!(t1.is_annotated);
    assert_eq!(t1.target_sha, c1.to_string());

    let t2 = create_tag(&repo_path, "v1.1.0-light", None, None).unwrap();
    assert!(!t2.is_annotated);
    assert_eq!(t2.target_sha, c2.to_string());

    // 重复创建应返回 TagExists
    let dup_err = create_tag(&repo_path, "v1.0.0", None, None).unwrap_err();
    assert_eq!(dup_err.code, GitErrorCode::TagExists);

    let tags = list_tags(&repo_path).unwrap();
    assert_eq!(tags.len(), 2);

    // 验证图谱上能准确挂载附注标签 v1.0.0（P1-3 修复）
    let page = get_commit_history_with_options(
        &repo_path,
        20,
        0,
        &CommitHistoryQuery {
            include_remotes: true,
            ..Default::default()
        },
    )
    .unwrap();
    let c1_node = page.commits.iter().find(|n| n.sha == c1.to_string()).unwrap();
    assert!(
        c1_node.refs.iter().any(|r| r.name == "v1.0.0" && r.is_tag),
        "附注标签必须通过 peel_to_commit 挂载到对应 CommitNode"
    );

    // 验证后端搜索过滤与文件路径过滤
    let search_page = get_commit_history_with_options(
        &repo_path,
        20,
        0,
        &CommitHistoryQuery {
            include_remotes: true,
            search: Some("beta".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(search_page.total, 1);
    assert_eq!(search_page.commits[0].sha, c2.to_string());

    let file_page = get_commit_history_with_options(
        &repo_path,
        20,
        0,
        &CommitHistoryQuery {
            include_remotes: true,
            file_path: Some("beta.txt".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(file_page.total, 1);
    assert_eq!(file_page.commits[0].sha, c2.to_string());

    // 验证提交详情（O(n) 单遍统计）与历史提交单文件 Diff
    let detail = get_commit_details_with_options(&repo_path, &c2.to_string(), None).unwrap();
    assert!(!detail.is_merge);
    assert_eq!(detail.compared_parent_sha.as_deref(), Some(c1.to_string().as_str()));
    assert_eq!(detail.changed_files.len(), 2);

    let c2_alpha_diff =
        get_commit_file_diff(&repo_path, &c2.to_string(), "alpha.txt", None, false, false).unwrap();
    assert_eq!(c2_alpha_diff.additions, 1);
    assert_eq!(c2_alpha_diff.deletions, 0);

    // 模拟远端独有提交：验证 refs/remotes/* 入图
    let sig = Signature::now("Remote", "r@r.r").unwrap();
    let c1_obj = fixture.repo.find_commit(c1).unwrap();
    let tree = c1_obj.tree().unwrap();
    let remote_only_oid = fixture
        .repo
        .commit(None, &sig, &sig, "remote only commit", &tree, &[&c1_obj])
        .unwrap();
    fixture
        .repo
        .reference("refs/remotes/origin/remote-feat", remote_only_oid, true, "fetch")
        .unwrap();

    let with_remotes = get_commit_history_with_options(
        &repo_path,
        20,
        0,
        &CommitHistoryQuery {
            include_remotes: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(with_remotes
        .commits
        .iter()
        .any(|c| c.sha == remote_only_oid.to_string()));

    // 删除标签
    delete_tag(&repo_path, "v1.0.0").unwrap();
    assert_eq!(list_tags(&repo_path).unwrap().len(), 1);
}

/// 5. Hunk 级暂存、取消暂存与丢弃 + Commit Amend
#[test]
fn test_hunk_staging_and_commit_amend() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 构造间隔足够远的两段内容以产生 2 个独立 Hunk
    let initial = (1..=20)
        .map(|i| format!("line {}", i))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fixture.write_file("multi.txt", &initial);
    let c1 = fixture.commit_all("initial multi");

    let modified = (1..=20)
        .map(|i| match i {
            2 => "line 2 MODIFIED_TOP".to_string(),
            19 => "line 19 MODIFIED_BOTTOM".to_string(),
            _ => format!("line {}", i),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fixture.write_file("multi.txt", &modified);

    let diff = get_file_diff_with_options(&repo_path, "multi.txt", false, false, false).unwrap();
    assert_eq!(diff.hunks.len(), 2, "应产生 2 个独立 Hunk");

    // 构造首个 Hunk 的标准补丁文本
    let hunk0 = &diff.hunks[0];
    let mut patch0 = format!("{}\n", hunk0.header);
    for l in &hunk0.lines {
        let prefix = match l.line_type {
            DiffLineType::Addition => '+',
            DiffLineType::Deletion => '-',
            DiffLineType::Context => ' ',
        };
        patch0.push(prefix);
        patch0.push_str(&l.content);
        if !l.content.ends_with('\n') {
            patch0.push('\n');
        }
    }

    // 仅暂存第一个 Hunk
    let st_after_hunk = stage_hunk(&repo_path, "multi.txt", &patch0).unwrap();
    assert_eq!(st_after_hunk.staged.len(), 1);
    assert_eq!(st_after_hunk.unstaged.len(), 1);

    // 取消暂存第一个 Hunk
    let st_after_unstage = unstage_hunk(&repo_path, "multi.txt", &patch0).unwrap();
    assert!(st_after_unstage.staged.is_empty());
    assert_eq!(st_after_unstage.unstaged.len(), 1);

    // 丢弃第一个 Hunk（底部修改应保留）
    discard_hunk(&repo_path, "multi.txt", &patch0).unwrap();
    let content_after = fixture.read_file("multi.txt");
    assert!(!content_after.contains("MODIFIED_TOP"));
    assert!(content_after.contains("MODIFIED_BOTTOM"));

    // 暂存剩余修改并使用 Amend 合并入最近一次提交
    stage_all(&repo_path).unwrap();
    let amended = commit_with_options(&repo_path, "amended commit msg", None, None, true).unwrap();
    assert_ne!(amended.sha, c1.to_string());
    assert_eq!(amended.summary, "amended commit msg");
}

/// 6. 冲突检测、四路读取、Ours/Theirs/Both/Custom 解决、Abort 与高阶分支/提交/Stash 操作
#[test]
fn test_conflict_resolution_branch_commit_ops_and_stash_detailed() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    fixture.write_file("shared.txt", "base line\n");
    let base_sha = fixture.commit_all("base").to_string();

    // 基于指定提交创建并检出分支
    create_branch_with_options(&repo_path, "feat-x", true, Some(&base_sha)).unwrap();
    fixture.write_file("shared.txt", "from feat-x\n");
    let feat_sha = fixture.commit_all("feat-x change").to_string();

    // 重命名分支
    rename_branch(&repo_path, "feat-x", "feat-renamed").unwrap();
    let branches = get_branches(&repo_path).unwrap();
    assert!(branches.local_branches.contains(&"feat-renamed".to_string()));
    let main_name = branches
        .local_branches
        .iter()
        .find(|b| b.as_str() != "feat-renamed")
        .cloned()
        .unwrap();

    // 切回主分支制造冲突
    checkout_branch(&repo_path, &main_name).unwrap();
    fixture.write_file("shared.txt", "from main\n");
    fixture.commit_all("main change");

    // 合并触发冲突：应返回 has_conflicts=true 而非失败崩溃
    let merge_res = merge_branch(&repo_path, "feat-renamed", false).unwrap();
    assert!(!merge_res.success);
    assert!(merge_res.has_conflicts);

    let repo_info = open_repository(&repo_path).unwrap();
    assert_eq!(repo_info.repo_state, RepoState::Merge);

    let st = get_status(&repo_path).unwrap();
    assert!(st.has_conflicts);
    assert_eq!(st.conflicted.len(), 1);
    assert_eq!(st.conflicted[0].status, FileDeltaStatus::Conflicted);

    // 读取四路冲突内容
    let conflict_content = get_conflict_content(&repo_path, "shared.txt").unwrap();
    assert!(!conflict_content.is_binary);
    assert_eq!(conflict_content.base.as_deref(), Some("base line\n"));
    assert_eq!(conflict_content.ours.as_deref(), Some("from main\n"));
    assert_eq!(conflict_content.theirs.as_deref(), Some("from feat-x\n"));

    // 先验证中止合并
    let st_abort = abort_operation(&repo_path).unwrap();
    assert!(st_abort.is_clean);
    assert_eq!(open_repository(&repo_path).unwrap().repo_state, RepoState::Clean);

    // 再次合并并使用 Both 策略解决冲突 + 提交
    let merge_res2 = merge_branch(&repo_path, "feat-renamed", false).unwrap();
    assert!(merge_res2.has_conflicts);
    let st_resolved = resolve_conflict(&repo_path, "shared.txt", ConflictStrategy::Both, None).unwrap();
    assert!(!st_resolved.has_conflicts);
    let resolved_text = fixture.read_file("shared.txt");
    assert!(resolved_text.contains("from main") && resolved_text.contains("from feat-x"));
    let merge_commit = commit_with_options(&repo_path, "merge resolved", None, None, false).unwrap();
    assert_eq!(merge_commit.parent_shas.len(), 2);

    // Revert / Reset / Cherry-pick / Checkout Commit
    let revert_res = revert_commit(&repo_path, &merge_commit.sha).unwrap();
    assert!(revert_res.success);

    let reset_res = reset_to_commit(&repo_path, &base_sha, ResetMode::Hard).unwrap();
    assert!(reset_res.success);
    assert_eq!(
        open_repository(&repo_path).unwrap().head_commit_sha.as_deref(),
        Some(base_sha.as_str())
    );

    let cp_res = cherry_pick_commit(&repo_path, &feat_sha).unwrap();
    assert!(cp_res.success);
    assert!(fixture.read_file("shared.txt").contains("from feat-x"));

    // Stash 详细列表、文件展示、apply 与 drop
    fixture.write_file("shared.txt", "wip edit\n");
    fixture.write_file("new_wip.txt", "untracked wip\n");
    stash_save(&repo_path, Some("my test stash"), true).unwrap();

    let stashes = stash_list_detailed(&repo_path).unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].index, 0);
    assert!(stashes[0].message.contains("my test stash"));

    let stash_files = stash_show_files(&repo_path, 0).unwrap();
    assert!(stash_files.iter().any(|f| f.path == "shared.txt"));
    assert!(stash_files.iter().any(|f| f.path == "new_wip.txt"));

    stash_apply(&repo_path, 0).unwrap();
    assert_eq!(stash_list_detailed(&repo_path).unwrap().len(), 1);
    stash_drop(&repo_path, 0).unwrap();
    assert!(stash_list_detailed(&repo_path).unwrap().is_empty());

    // 清理工作区后验证游离检出提交
    discard_changes(&repo_path, &["shared.txt".to_string(), "new_wip.txt".to_string()]).unwrap();
    checkout_commit(&repo_path, &base_sha).unwrap();
    let detached_info = open_repository(&repo_path).unwrap();
    assert!(detached_info.is_detached);
    assert_eq!(detached_info.head_commit_sha.as_deref(), Some(base_sha.as_str()));
}
