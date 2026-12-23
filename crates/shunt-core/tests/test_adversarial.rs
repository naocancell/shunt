mod common;
use common::TestRepoFixture;
use git2::Signature;
use shunt_core::commands::diff::get_file_diff as cmd_get_file_diff;
use shunt_core::commands::history::{get_commit_details as cmd_get_commit_details, get_commit_history as cmd_get_commit_history};
use shunt_core::commands::repo::{get_branches as cmd_get_branches, open_repository as cmd_open_repository};
use shunt_core::commands::staging::{
    commit as cmd_commit, discard_changes as cmd_discard_changes, stage_all as cmd_stage_all,
    stage_files as cmd_stage_files, unstage_all as cmd_unstage_all, unstage_files as cmd_unstage_files,
};
use shunt_core::commands::status::get_status as cmd_get_status;
use shunt_core::git::diff_generator::get_file_diff;
use shunt_core::git::error::GitErrorCode;
use shunt_core::git::graph_builder::{get_commit_details, get_commit_history};
use shunt_core::git::repo_manager::{get_branches, open_repository};
use shunt_core::git::staging_engine::{
    commit, discard_changes, stage_all, stage_files, unstage_all, unstage_files,
};
use shunt_core::git::status_tracker::get_status;
use shunt_core::git::types::FileDeltaStatus;
use std::fs;
use tempfile::TempDir;

/// 1. 非 Git 目录与异常路径挑战
#[test]
fn test_adversarial_non_git_and_invalid_paths() {
    // A. 绝对不存在的路径
    let non_existent = "C:/path_definitely_not_exist_987654321/abc";
    let err_open = open_repository(non_existent).unwrap_err();
    assert_eq!(err_open.code, GitErrorCode::RepoNotFound);

    // B. 存在的普通空目录（不是 Git 仓库）
    let temp_empty_dir = TempDir::new().unwrap();
    let empty_dir_path = temp_empty_dir
        .path()
        .to_string_lossy()
        .replace('\\', "/");

    let err_open_non_git = open_repository(&empty_dir_path).unwrap_err();
    assert_eq!(err_open_non_git.code, GitErrorCode::InvalidGitRepo);

    let err_branches = get_branches(&empty_dir_path).unwrap_err();
    assert_eq!(err_branches.code, GitErrorCode::InvalidGitRepo);

    let err_status = get_status(&empty_dir_path).unwrap_err();
    assert_eq!(err_status.code, GitErrorCode::InvalidGitRepo);

    let err_stage = stage_files(&empty_dir_path, &["test.txt".to_string()]).unwrap_err();
    assert_eq!(err_stage.code, GitErrorCode::InvalidGitRepo);

    let err_stage_all = stage_all(&empty_dir_path).unwrap_err();
    assert_eq!(err_stage_all.code, GitErrorCode::InvalidGitRepo);

    let err_unstage = unstage_files(&empty_dir_path, &["test.txt".to_string()]).unwrap_err();
    assert_eq!(err_unstage.code, GitErrorCode::InvalidGitRepo);

    let err_unstage_all = unstage_all(&empty_dir_path).unwrap_err();
    assert_eq!(err_unstage_all.code, GitErrorCode::InvalidGitRepo);

    let err_discard = discard_changes(&empty_dir_path, &["test.txt".to_string()]).unwrap_err();
    assert_eq!(err_discard.code, GitErrorCode::InvalidGitRepo);

    let err_commit = commit(&empty_dir_path, "msg", None, None).unwrap_err();
    assert_eq!(err_commit.code, GitErrorCode::InvalidGitRepo);

    let err_diff = get_file_diff(&empty_dir_path, "test.txt", false).unwrap_err();
    assert_eq!(err_diff.code, GitErrorCode::InvalidGitRepo);

    let err_history = get_commit_history(&empty_dir_path, 10, 0).unwrap_err();
    assert_eq!(err_history.code, GitErrorCode::InvalidGitRepo);

    let err_details = get_commit_details(&empty_dir_path, "abc").unwrap_err();
    assert_eq!(err_details.code, GitErrorCode::InvalidGitRepo);

    // C. 路径穿越攻击校验
    let fixture = TestRepoFixture::new();
    let discard_traversal_err =
        discard_changes(&fixture.path_str(), &["../../secret.txt".to_string()]).unwrap_err();
    assert_eq!(discard_traversal_err.code, GitErrorCode::InvalidPath);
    assert!(discard_traversal_err.message.contains("非法"));
}

/// 2. 空初始仓库与未提交分支（Unborn HEAD）挑战
#[test]
fn test_adversarial_empty_repository_lifecycle() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // A. 初始空仓库元数据
    let info = open_repository(&repo_path).unwrap();
    assert!(info.is_empty);
    assert!(!info.is_detached);
    assert!(info.head_commit_sha.is_none());
    assert!(info.current_branch.is_some()); // e.g. "master" or "main"

    // B. 分支列表应为空
    let branches = get_branches(&repo_path).unwrap();
    assert!(branches.local_branches.is_empty());
    assert!(branches.remote_branches.is_empty());
    assert!(branches.current_branch.is_some());

    // C. 提交历史应优雅返回空
    let history = get_commit_history(&repo_path, 10, 0).unwrap();
    assert_eq!(history.total, 0);
    assert!(history.commits.is_empty());
    assert!(!history.has_more);

    // D. 详情查询无效 SHA 应返回 CommitNotFound
    let err_detail = get_commit_details(&repo_path, "0000000000000000000000000000000000000000").unwrap_err();
    assert_eq!(err_detail.code, GitErrorCode::CommitNotFound);

    // E. 空提交防护：暂存区为空时尝试 commit 必须拒绝
    let err_empty_commit = commit(&repo_path, "Initial commit", None, None).unwrap_err();
    assert_eq!(err_empty_commit.code, GitErrorCode::EmptyIndex);

    // F. 空提交说明防护
    let err_blank_msg = commit(&repo_path, "   \n\t  ", None, None).unwrap_err();
    assert_eq!(err_blank_msg.code, GitErrorCode::EmptyCommitMessage);

    // G. 空仓库工作区创建文件并暂存
    fixture.write_file("init.txt", "initial file content\n");
    let status1 = get_status(&repo_path).unwrap();
    assert_eq!(status1.untracked.len(), 1);

    stage_files(&repo_path, &["init.txt".to_string()]).unwrap();
    let status2 = get_status(&repo_path).unwrap();
    assert_eq!(status2.staged.len(), 1);
    assert_eq!(status2.staged[0].status, FileDeltaStatus::Added);

    // H. 首个提交前撤销暂存（unstage_files & unstage_all）
    unstage_files(&repo_path, &["init.txt".to_string()]).unwrap();
    let status3 = get_status(&repo_path).unwrap();
    assert_eq!(status3.staged.len(), 0);
    assert_eq!(status3.untracked.len(), 1);

    stage_all(&repo_path).unwrap();
    let status4 = get_status(&repo_path).unwrap();
    assert_eq!(status4.staged.len(), 1);

    unstage_all(&repo_path).unwrap();
    let status5 = get_status(&repo_path).unwrap();
    assert_eq!(status5.staged.len(), 0);

    // I. 首个有效原子提交
    stage_all(&repo_path).unwrap();
    let node = commit(&repo_path, "First valid commit", Some("Tester"), Some("tester@test.com")).unwrap();
    assert_eq!(node.summary, "First valid commit");
    assert!(node.parent_shas.is_empty());

    let post_info = open_repository(&repo_path).unwrap();
    assert!(!post_info.is_empty);
    assert_eq!(post_info.head_commit_sha, Some(node.sha));
}

/// 3. 游离 HEAD（Detached HEAD）状态全链路挑战
#[test]
fn test_adversarial_detached_head_workflow() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 建立 2 个连续提交
    fixture.write_file("file.txt", "v1\n");
    let c1_oid = fixture.commit_all("Commit 1");

    fixture.write_file("file.txt", "v2\n");
    let _c2_oid = fixture.commit_all("Commit 2");

    // 将 HEAD 分离并指向 c1
    fixture.repo.set_head_detached(c1_oid).unwrap();

    // 验证 open_repository 识别 detached HEAD
    let info = open_repository(&repo_path).unwrap();
    assert!(info.is_detached);
    assert_eq!(info.current_branch, None);
    assert_eq!(info.head_commit_sha, Some(c1_oid.to_string()));

    // 验证 get_branches 识别 detached HEAD
    let branches = get_branches(&repo_path).unwrap();
    assert_eq!(branches.current_branch, None);

    // 在 detached HEAD 下做修改并提交
    fixture.write_file("detached.txt", "detached work\n");
    stage_all(&repo_path).unwrap();
    let detached_commit = commit(&repo_path, "Commit on detached HEAD", None, None).unwrap();
    assert_eq!(detached_commit.parent_shas, vec![c1_oid.to_string()]);

    // 验证新提交成功，且 HEAD 依然处于 detached 状态并更新到新 commit
    let info_after = open_repository(&repo_path).unwrap();
    assert!(info_after.is_detached);
    assert_eq!(info_after.head_commit_sha, Some(detached_commit.sha.clone()));

    // 图谱能够查到这个 detached commit
    let history = get_commit_history(&repo_path, 10, 0).unwrap();
    assert!(history.commits.iter().any(|c| c.sha == detached_commit.sha));
    let head_node = history.commits.iter().find(|c| c.sha == detached_commit.sha).unwrap();
    assert!(head_node.refs.iter().any(|r| r.name == "HEAD" && r.is_head));
}

/// 4. 二进制文件安全性与边界挑战（发现 Bug：删除二进制文件时 is_binary 判定为 false）
#[test]
fn test_adversarial_binary_files() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 构造包含 null-byte 以及各种二进制字节序列的数据
    let mut binary_content = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x01];
    binary_content.extend_from_slice(&[0u8; 1024]);
    binary_content.push(0xFF);

    fixture.write_binary_file("image.png", &binary_content);

    // 未暂存状态下工作区 diff
    let diff_unstaged = get_file_diff(&repo_path, "image.png", false).unwrap();
    assert!(diff_unstaged.is_binary);
    assert_eq!(diff_unstaged.hunks.len(), 0);
    assert_eq!(diff_unstaged.additions, 0);
    assert_eq!(diff_unstaged.deletions, 0);

    // 暂存后 diff
    stage_files(&repo_path, &["image.png".to_string()]).unwrap();
    let diff_staged = get_file_diff(&repo_path, "image.png", true).unwrap();
    assert!(diff_staged.is_binary);
    assert_eq!(diff_staged.hunks.len(), 0);

    // 提交二进制文件
    let commit_node = commit(&repo_path, "Add binary image", None, None).unwrap();
    let details = get_commit_details(&repo_path, &commit_node.sha).unwrap();
    assert_eq!(details.changed_files.len(), 1);
    assert_eq!(details.changed_files[0].path, "image.png");

    // 修改二进制文件
    binary_content.push(0x42);
    fixture.write_binary_file("image.png", &binary_content);

    let status = get_status(&repo_path).unwrap();
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.unstaged[0].status, FileDeltaStatus::Modified);

    let diff_mod = get_file_diff(&repo_path, "image.png", false).unwrap();
    assert!(diff_mod.is_binary);

    // 丢弃二进制修改
    discard_changes(&repo_path, &["image.png".to_string()]).unwrap();
    let status_after_discard = get_status(&repo_path).unwrap();
    assert!(status_after_discard.is_clean);

    // 删除二进制文件并暂存
    fixture.remove_file("image.png");
    stage_files(&repo_path, &["image.png".to_string()]).unwrap();
    let status_deleted = get_status(&repo_path).unwrap();
    assert_eq!(status_deleted.staged.len(), 1);
    assert_eq!(status_deleted.staged[0].status, FileDeltaStatus::Deleted);

    let diff_del = get_file_diff(&repo_path, "image.png", true).unwrap();
    // 修复后验证：删除二进制文件并暂存时，正确检测 HEAD 树中的历史 blob，断言 is_binary 为 true
    assert!(
        diff_del.is_binary,
        "Verified fix: diff_del.is_binary must be true when binary file is deleted"
    );
}

/// 5. 已删除文件全链路（检测、暂存、撤销、恢复、提交）挑战
#[test]
fn test_adversarial_deleted_files_lifecycle() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    fixture.write_file("doc1.txt", "document 1 content\n");
    fixture.write_file("doc2.txt", "document 2 content\n");
    fixture.write_file("doc3.txt", "document 3 content\n");
    fixture.commit_all("Base commit with docs");

    // 工作区物理删除 doc1.txt 与 doc2.txt
    fixture.remove_file("doc1.txt");
    fixture.remove_file("doc2.txt");

    let status1 = get_status(&repo_path).unwrap();
    assert_eq!(status1.unstaged.len(), 2);
    assert!(status1.unstaged.iter().all(|f| f.status == FileDeltaStatus::Deleted));

    // 丢弃 doc1 的删除 -> 验证从暂存区 index 成功恢复原文件内容
    discard_changes(&repo_path, &["doc1.txt".to_string()]).unwrap();
    let restored = fixture.read_file("doc1.txt").replace("\r\n", "\n");
    assert_eq!(restored, "document 1 content\n");
    let status2 = get_status(&repo_path).unwrap();
    assert_eq!(status2.unstaged.len(), 1);
    assert_eq!(status2.unstaged[0].path, "doc2.txt");

    // 暂存 doc2 的删除
    stage_files(&repo_path, &["doc2.txt".to_string()]).unwrap();
    let status3 = get_status(&repo_path).unwrap();
    assert_eq!(status3.staged.len(), 1);
    assert_eq!(status3.staged[0].path, "doc2.txt");
    assert_eq!(status3.staged[0].status, FileDeltaStatus::Deleted);

    // 撤销暂存删除 (unstage_files)
    unstage_files(&repo_path, &["doc2.txt".to_string()]).unwrap();
    let status4 = get_status(&repo_path).unwrap();
    assert_eq!(status4.staged.len(), 0);
    assert_eq!(status4.unstaged.len(), 1);
    assert_eq!(status4.unstaged[0].status, FileDeltaStatus::Deleted);

    // 批量暂存所有变动（包含删除）
    stage_all(&repo_path).unwrap();
    let status5 = get_status(&repo_path).unwrap();
    assert_eq!(status5.staged.len(), 1);
    assert_eq!(status5.staged[0].status, FileDeltaStatus::Deleted);

    // 提交删除变动
    let commit_del = commit(&repo_path, "Remove doc2", None, None).unwrap();
    let details = get_commit_details(&repo_path, &commit_del.sha).unwrap();
    assert_eq!(details.changed_files.len(), 1);
    assert_eq!(details.changed_files[0].path, "doc2.txt");
    assert_eq!(details.changed_files[0].status, FileDeltaStatus::Deleted);
}

/// 6. 多分支与三方/多分叉合并（Multi-branch / Octopus merges）图谱挑战
#[test]
fn test_adversarial_multi_branch_merges_and_graph() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 根提交
    fixture.write_file("root.txt", "root\n");
    let root_oid = fixture.commit_all("Root commit");
    let root_commit = fixture.repo.find_commit(root_oid).unwrap();
    let sig = Signature::now("Test Runner", "test@shunt.internal").unwrap();

    // 分支 1: branch_a
    let _ = fixture.repo.branch("branch_a", &root_commit, false).unwrap();
    let mut ref_a = fixture.repo.find_reference("refs/heads/branch_a").unwrap();
    fixture.write_file("a.txt", "from branch a\n");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("a.txt")).unwrap();
    index.write().unwrap();
    let tree_a = fixture.repo.find_tree(index.write_tree().unwrap()).unwrap();
    let commit_a_oid = fixture.repo.commit(None, &sig, &sig, "Commit on A", &tree_a, &[&root_commit]).unwrap();
    ref_a.set_target(commit_a_oid, "move a").unwrap();
    let commit_a = fixture.repo.find_commit(commit_a_oid).unwrap();

    // 分支 2: branch_b
    let _ = fixture.repo.branch("branch_b", &root_commit, false).unwrap();
    let mut ref_b = fixture.repo.find_reference("refs/heads/branch_b").unwrap();
    fixture.write_file("b.txt", "from branch b\n");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("b.txt")).unwrap();
    index.write().unwrap();
    let tree_b = fixture.repo.find_tree(index.write_tree().unwrap()).unwrap();
    let commit_b_oid = fixture.repo.commit(None, &sig, &sig, "Commit on B", &tree_b, &[&root_commit]).unwrap();
    ref_b.set_target(commit_b_oid, "move b").unwrap();
    let commit_b = fixture.repo.find_commit(commit_b_oid).unwrap();

    // 分支 3: main 上产生提交
    fixture.write_file("main.txt", "from main\n");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("main.txt")).unwrap();
    index.write().unwrap();
    let tree_main = fixture.repo.find_tree(index.write_tree().unwrap()).unwrap();
    let commit_main_oid = fixture.repo.commit(Some("HEAD"), &sig, &sig, "Commit on Main", &tree_main, &[&root_commit]).unwrap();
    let commit_main = fixture.repo.find_commit(commit_main_oid).unwrap();

    // 执行三方合并（Octopus Merge：main, branch_a, branch_b）
    fixture.write_file("merged_all.txt", "octopus merge\n");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("merged_all.txt")).unwrap();
    index.write().unwrap();
    let tree_octopus = fixture.repo.find_tree(index.write_tree().unwrap()).unwrap();

    let octopus_oid = fixture
        .repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            "Octopus merge: main, A, and B",
            &tree_octopus,
            &[&commit_main, &commit_a, &commit_b],
        )
        .unwrap();

    // 拓扑图谱分析
    let history = get_commit_history(&repo_path, 50, 0).unwrap();
    assert_eq!(history.total, 5); // root, A, B, main, octopus

    let octopus_node = history
        .commits
        .iter()
        .find(|c| c.sha == octopus_oid.to_string())
        .expect("Octopus 提交必须存在");

    assert_eq!(octopus_node.parent_shas.len(), 3);
    assert_eq!(octopus_node.connections.len(), 3);

    // 分页边界测试（offset 超过 total）
    let empty_page = get_commit_history(&repo_path, 10, 100).unwrap();
    assert_eq!(empty_page.commits.len(), 0);
    assert_eq!(empty_page.total, 5);
    assert!(!empty_page.has_more);

    // 检查详情
    let detail = get_commit_details(&repo_path, &octopus_oid.to_string()).unwrap();
    assert_eq!(detail.parent_shas.len(), 3);
    assert!(detail.changed_files.iter().any(|f| f.path == "merged_all.txt"));
}

/// 7. 索引锁（index.lock）与并发错误防护
#[test]
fn test_adversarial_index_locked_handling() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 创建人工 index.lock 模拟外部 git 或其他进程占用锁
    let lock_file = fixture.temp_dir.path().join(".git").join("index.lock");
    fs::write(&lock_file, "locked").unwrap();

    fixture.write_file("newfile.txt", "hello");

    // 尝试 stage_files：必须优雅报错 IndexLocked，绝不 panic
    let err_stage = stage_files(&repo_path, &["newfile.txt".to_string()]).unwrap_err();
    assert_eq!(err_stage.code, GitErrorCode::IndexLocked);

    // 清理锁文件后恢复正常
    let _ = fs::remove_file(&lock_file);
    stage_files(&repo_path, &["newfile.txt".to_string()]).unwrap();
    let status = get_status(&repo_path).unwrap();
    assert_eq!(status.staged.len(), 1);
}

/// 8. 非法或不存在的文件 Diff / Commit 异常防御
#[test]
fn test_adversarial_non_existent_diff_and_commit() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    fixture.write_file("base.txt", "base");
    fixture.commit_all("Base");

    // 对不存在的文件请求 diff：不应 panic，应返回 0 差异对象
    let diff = get_file_diff(&repo_path, "no_such_file.txt", false).unwrap();
    assert_eq!(diff.additions, 0);
    assert_eq!(diff.deletions, 0);
    assert!(diff.hunks.is_empty());

    // 提交无变动的修改：应被拦截为 EmptyIndex
    let err_empty = commit(&repo_path, "No changes commit", None, None).unwrap_err();
    assert_eq!(err_empty.code, GitErrorCode::EmptyIndex);

    // 查询伪造/损坏的 Commit SHA：应返回 CommitNotFound
    let err_c1 = get_commit_details(&repo_path, "not_a_valid_sha").unwrap_err();
    assert_eq!(err_c1.code, GitErrorCode::CommitNotFound);

    let err_c2 = get_commit_details(&repo_path, "1234567890123456789012345678901234567890").unwrap_err();
    assert_eq!(err_c2.code, GitErrorCode::CommitNotFound);
}

/// 9. 合并冲突状态下的系统韧性与零崩溃验证
#[test]
fn test_adversarial_merge_conflicts() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 基础提交
    fixture.write_file("shared.txt", "original line 1\noriginal line 2\n");
    let base_oid = fixture.commit_all("Base commit");
    let base_commit = fixture.repo.find_commit(base_oid).unwrap();

    // 分支 feat_conflict
    let _ = fixture.repo.branch("feat_conflict", &base_commit, false).unwrap();
    let _feat_annotated = fixture.repo.find_annotated_commit(base_oid).unwrap();
    let _sig = Signature::now("Tester", "tester@test.com").unwrap();

    fixture.write_file("shared.txt", "branch A content\n");
    let c_a_oid = fixture.commit_all("Commit on A");
    let c_a_annotated = fixture.repo.find_annotated_commit(c_a_oid).unwrap();

    // 切换至 feat_conflict 分支
    fixture.repo.set_head("refs/heads/feat_conflict").unwrap();
    let mut checkout_opts = git2::build::CheckoutBuilder::new();
    checkout_opts.force();
    fixture.repo.checkout_head(Some(&mut checkout_opts)).unwrap();

    // 在 feat_conflict 分支写入不同内容产生冲突
    fixture.write_file("shared.txt", "branch B conflicting content\n");
    let _ = fixture.commit_all("Commit on B");

    // 调用 git2::Repository::merge 触发冲突
    let mut merge_opts = git2::MergeOptions::new();
    fixture
        .repo
        .merge(&[&c_a_annotated], Some(&mut merge_opts), None)
        .unwrap();

    // 验证状态读取：has_conflicts 必须为 true，且 status 正确识别为 Conflicted
    let status = get_status(&repo_path).unwrap();
    assert!(status.has_conflicts);
    assert!(status.unstaged.iter().any(|f| f.status == FileDeltaStatus::Conflicted));

    // 在存在冲突且未标记解决时尝试 commit：必须拦截并报错 MergeConflict，绝不 panic
    let err_commit = commit(&repo_path, "Attempt commit conflicted", None, None).unwrap_err();
    assert_eq!(err_commit.code, GitErrorCode::MergeConflict);

    // 解决冲突：工作区写入最终内容并暂存
    fixture.write_file("shared.txt", "resolved content\n");
    stage_files(&repo_path, &["shared.txt".to_string()]).unwrap();

    let status_resolved = get_status(&repo_path).unwrap();
    assert!(!status_resolved.has_conflicts);

    // 解决后提交：必须能够正常完成合并提交并清除 MERGE_HEAD
    let merge_commit_node = commit(&repo_path, "Resolve conflict commit", None, None).unwrap();
    assert_eq!(merge_commit_node.parent_shas.len(), 2);
}

/// 10. Tauri 命令层（IPC Commands）无效路径与边界防御测试
#[tokio::test]
async fn test_adversarial_ipc_commands_safety() {
    // A. 传入空字符串作为 repo_path 参数时，底层应返回错误而非 panic
    let err_repo = cmd_open_repository(String::new()).await.unwrap_err();
    assert!(err_repo.code == GitErrorCode::RepoNotFound || err_repo.code == GitErrorCode::InvalidGitRepo);

    let err_branches = cmd_get_branches(String::new()).await.unwrap_err();
    assert!(err_branches.code == GitErrorCode::InvalidGitRepo || err_branches.code == GitErrorCode::RepoNotFound);

    let err_status = cmd_get_status(String::new()).await.unwrap_err();
    assert!(err_status.code == GitErrorCode::InvalidGitRepo || err_status.code == GitErrorCode::RepoNotFound);

    let err_stage = cmd_stage_files(String::new(), vec!["file.txt".to_string()]).await.unwrap_err();
    assert!(err_stage.code == GitErrorCode::InvalidGitRepo || err_stage.code == GitErrorCode::RepoNotFound);

    let err_stage_all = cmd_stage_all(String::new()).await.unwrap_err();
    assert!(err_stage_all.code == GitErrorCode::InvalidGitRepo || err_stage_all.code == GitErrorCode::RepoNotFound);

    let err_unstage = cmd_unstage_files(String::new(), vec!["file.txt".to_string()]).await.unwrap_err();
    assert!(err_unstage.code == GitErrorCode::InvalidGitRepo || err_unstage.code == GitErrorCode::RepoNotFound);

    let err_unstage_all = cmd_unstage_all(String::new()).await.unwrap_err();
    assert!(err_unstage_all.code == GitErrorCode::InvalidGitRepo || err_unstage_all.code == GitErrorCode::RepoNotFound);

    let err_discard = cmd_discard_changes(String::new(), vec!["file.txt".to_string()]).await.unwrap_err();
    assert!(err_discard.code == GitErrorCode::InvalidGitRepo || err_discard.code == GitErrorCode::RepoNotFound);

    let err_commit = cmd_commit(String::new(), "msg".to_string(), None, None, None).await.unwrap_err();
    assert!(err_commit.code == GitErrorCode::InvalidGitRepo || err_commit.code == GitErrorCode::RepoNotFound);

    // B. Diff 接口传入有效 repo 但空文件路径
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();
    let diff_result = cmd_get_file_diff(repo_path.clone(), String::new(), false, None, None).await.unwrap();
    assert_eq!(diff_result.additions, 0);

    // C. History 传入无效 commit_id
    let err_history = cmd_get_commit_details(repo_path.clone(), "invalid_sha".to_string(), None).await.unwrap_err();
    assert_eq!(err_history.code, GitErrorCode::CommitNotFound);

    // D. 正常参数异步执行
    let history_page = cmd_get_commit_history(repo_path, Some(10), Some(0), None, None, None, None).await.unwrap();
    assert_eq!(history_page.total, 0);
}

/// 11. 前端与后端契约对齐深度检验（BranchList 结构反序列化对比）
#[test]
fn test_adversarial_contract_branch_list_aligned() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("init.txt", "hello");
    fixture.commit_all("Initial");

    let branches = get_branches(&fixture.path_str()).unwrap();
    let json_val = serde_json::to_value(&branches).unwrap();

    // 检查 local_branches 字段在 JSON 序列化后的实际形态
    let local_arr = json_val["local_branches"].as_array().unwrap();
    assert!(!local_arr.is_empty());

    // 验证：后端返回的 local_branches 为纯字符串数组，与前端 src/types/git.ts 中的 local_branches: string[] 契约 100% 对齐
    assert!(
        local_arr[0].is_string(),
        "Verified fix: local_branches contains JSON strings, fully aligned with frontend string[] contract"
    );
    assert_eq!(local_arr[0].as_str().unwrap(), "master");

    // 验证扩展元数据保留
    assert!(!branches.local_branch_items.is_empty());
    assert_eq!(branches.local_branch_items[0].name, "master");
}

/// 12. Git CLI 非交互环境变量与超时保护验证（P0-4）
#[test]
fn test_adversarial_git_cli_timeout_and_env() {
    use shunt_core::git::cli_fallback::{create_git_command, run_git_cli_with_timeout};
    use std::time::Duration;

    let fixture = TestRepoFixture::new();
    let cmd = create_git_command(&fixture.path_str());

    // 验证非交互环境变量已注入
    let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
    assert_eq!(
        envs.get(std::ffi::OsStr::new("GIT_TERMINAL_PROMPT")).and_then(|v| *v),
        Some(std::ffi::OsStr::new("0"))
    );
    assert_eq!(
        envs.get(std::ffi::OsStr::new("GCM_INTERACTIVE")).and_then(|v| *v),
        Some(std::ffi::OsStr::new("never"))
    );
    assert_eq!(
        envs.get(std::ffi::OsStr::new("GIT_SSH_COMMAND")).and_then(|v| *v),
        Some(std::ffi::OsStr::new("ssh -o BatchMode=yes"))
    );

    // 验证超时机制：给 0ms 超时执行命令，模拟挂起或超时响应
    let res = run_git_cli_with_timeout(&fixture.path_str(), &["status"], Duration::from_millis(0));
    assert!(res.is_err(), "超短超时必须触发超时中止");
    let err = res.unwrap_err();
    assert_eq!(err.code, GitErrorCode::Timeout);
    let details_str = err.details.as_deref().unwrap_or("");
    assert!(err.message.contains("超时") || details_str.contains("超时"));
}

/// 13. P0-1 路径穿越与任意文件删除对抗防护深度验证
#[test]
fn test_adversarial_p01_path_traversal_and_arbitrary_deletion_protection() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 1. 外部金丝雀敏感文件（模拟系统关键目录文件，例如重要文档或配置文件）
    let external_dir = tempfile::tempdir().unwrap();
    let canary_file = external_dir.path().join("canary_victim.txt");
    std::fs::write(&canary_file, "CRITICAL_EXTERNAL_SECURITY_DATA").unwrap();
    assert!(canary_file.exists());
    let canary_str_native = canary_file.to_string_lossy().to_string();
    let canary_str_slash = canary_str_native.replace('\\', "/");

    // 构造全谱系攻击向量集合
    let attack_vectors = vec![
        canary_str_native.clone(),
        canary_str_slash.clone(),
        // 驱动器相对路径（Windows 下 is_relative 为 true 但包含 Prefix）
        "C:victim.txt".to_string(),
        "D:secret.txt".to_string(),
        "C:..\\evil.txt".to_string(),
        // 根相对路径（Windows 下 is_relative 为 true 但包含 RootDir）
        "/etc/passwd".to_string(),
        r"\Windows\System32\calc.exe".to_string(),
        "/Windows/temp/evil.txt".to_string(),
        // UNC 与设备命名空间
        r"\\server\share\file.txt".to_string(),
        "//server/share/file.txt".to_string(),
        r"\\?\C:\evil.txt".to_string(),
        r"\\.\COM1".to_string(),
        // 目录穿越跳出工作区
        "../../secret.txt".to_string(),
        r"..\..\secret.txt".to_string(),
        "a/../../b.txt".to_string(),
        "foo/bar/../../../evil.txt".to_string(),
        // 仓库根目录自毁攻击（杜绝 remove_dir_all 物理抹除工作区自身）
        ".".to_string(),
        "./".to_string(),
        r".\".to_string(),
        "./.".to_string(),
        // 空字节截断注入
        "victim\0.txt".to_string(),
        "foo/\0/bar".to_string(),
        "\0".to_string(),
        // DOS 保留设备名称
        "CON".to_string(),
        "PRN".to_string(),
        "AUX".to_string(),
        "NUL".to_string(),
        "COM1".to_string(),
        "LPT1".to_string(),
    ];

    for attack in &attack_vectors {
        // A. discard_changes 安全防护拦截验证
        let err_discard = discard_changes(&repo_path, std::slice::from_ref(attack)).unwrap_err();
        assert_eq!(
            err_discard.code,
            GitErrorCode::InvalidPath,
            "discard_changes 必须将攻击向量判定为 InvalidPath: {}",
            attack
        );
        assert!(
            err_discard.message.contains("非法"),
            "discard_changes 错误提示必须包含非法说明，实际为: {}",
            err_discard.message
        );

        // B. stage_files 安全防护拦截验证
        let err_stage = stage_files(&repo_path, std::slice::from_ref(attack)).unwrap_err();
        assert_eq!(
            err_stage.code,
            GitErrorCode::InvalidPath,
            "stage_files 必须将攻击向量判定为 InvalidPath: {}",
            attack
        );
        assert!(
            err_stage.message.contains("非法"),
            "stage_files 错误提示必须包含非法说明: {}",
            err_stage.message
        );

        // C. unstage_files 安全防护拦截验证
        let err_unstage = unstage_files(&repo_path, std::slice::from_ref(attack)).unwrap_err();
        assert_eq!(
            err_unstage.code,
            GitErrorCode::InvalidPath,
            "unstage_files 必须将攻击向量判定为 InvalidPath: {}",
            attack
        );
        assert!(
            err_unstage.message.contains("非法"),
            "unstage_files 错误提示必须包含非法说明: {}",
            err_unstage.message
        );

        // D. get_file_diff 安全防护拦截验证
        let err_diff = get_file_diff(&repo_path, attack, false).unwrap_err();
        assert_eq!(
            err_diff.code,
            GitErrorCode::InvalidPath,
            "get_file_diff 必须将攻击向量判定为 InvalidPath: {}",
            attack
        );
        assert!(
            err_diff.message.contains("非法"),
            "get_file_diff 错误提示必须包含非法说明: {}",
            err_diff.message
        );
    }

    // 核心安全物理断言：外部金丝雀文件必须完好无损，绝不能被物理删除或修改！
    assert!(
        canary_file.exists(),
        "P0-1 核心安全漏洞触发：外部文件被 discard_changes 意外删除！"
    );
    assert_eq!(
        std::fs::read_to_string(&canary_file).unwrap(),
        "CRITICAL_EXTERNAL_SECURITY_DATA",
        "外部文件内容发生改变！"
    );

    // 仓库目录完整性断言：工作区根目录自身不能被破坏
    assert!(
        fixture.temp_dir.path().exists(),
        "仓库根目录被非法删除！"
    );
}

/// 14. P0-1 批处理全量前置原子预校验（Fail-Fast / All-or-Nothing）验证
#[test]
fn test_adversarial_p01_batch_atomicity_and_zero_side_effects() {
    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 准备一个已跟踪提交的文件
    fixture.write_file("tracked.txt", "initial committed content\n");
    fixture.commit_all("Initial commit");

    // 工作区中产生修改
    fixture.write_file("tracked.txt", "modified content that should be preserved on fail\n");

    // 工作区中产生未跟踪文件
    fixture.write_file("untracked.txt", "untracked file that must not be deleted on fail\n");

    let status_before = get_status(&repo_path).unwrap();
    assert_eq!(status_before.unstaged.len(), 1);
    assert_eq!(status_before.untracked.len(), 1);

    // 在外部创建金丝雀文件
    let external_dir = tempfile::tempdir().unwrap();
    let canary_file = external_dir.path().join("canary_batch.txt");
    std::fs::write(&canary_file, "canary data").unwrap();
    let canary_path_str = canary_file.to_string_lossy().to_string();

    // 构造批处理请求：将合法文件与非法恶意路径混合
    let malicious_batch = vec![
        "untracked.txt".to_string(),
        canary_path_str.clone(),
        "tracked.txt".to_string(),
    ];

    // 调用 discard_changes 尝试执行混杂批次
    let res_discard = discard_changes(&repo_path, &malicious_batch);
    assert!(
        res_discard.is_err(),
        "混合非法路径的批次必须立即被拒绝"
    );
    let err = res_discard.unwrap_err();
    assert_eq!(err.code, GitErrorCode::InvalidPath);

    // 验证原子性与零副作用 (All-or-Nothing)：
    // 1. untracked.txt 绝不能被删除（即使它排在恶意路径之前）
    assert!(
        fixture.temp_dir.path().join("untracked.txt").exists(),
        "原子性破坏：排在恶意路径前的合法未跟踪文件被意外删除了！"
    );

    // 2. tracked.txt 的工作区修改绝不能被丢弃
    assert_eq!(
        fixture.read_file("tracked.txt"),
        "modified content that should be preserved on fail\n",
        "原子性破坏：工作区已修改文件被意外还原了！"
    );

    // 3. 外部金丝雀文件绝对未被删除
    assert!(canary_file.exists());

    // 4. 暂存区操作 stage_files 的原子性验证
    let stage_batch = vec![
        "tracked.txt".to_string(),
        canary_path_str.clone(),
    ];
    let res_stage = stage_files(&repo_path, &stage_batch);
    assert!(res_stage.is_err(), "混合非法路径的 stage 必须被拒绝");

    let status_after_stage_fail = get_status(&repo_path).unwrap();
    assert!(
        status_after_stage_fail.staged.is_empty(),
        "原子性破坏：stage 批次失败后不应向暂存区提交任何修改条目"
    );
}

/// 14. P0-2 安全分支删除协议回归测试（已合并分支安全删除、未合并分支阻断拦截与提交计数、强制删除）
#[test]
fn test_adversarial_p02_safe_branch_deletion_protocol() {
    use shunt_core::git::remote_and_branch::{checkout_branch, create_branch, delete_branch};

    let fixture = TestRepoFixture::new();
    let repo_path = fixture.path_str();

    // 初始提交建立基础 HEAD
    fixture.write_file("init.txt", "initial commit\n");
    fixture.commit_all("Initial commit");

    let initial_branches = get_branches(&repo_path).unwrap();
    let main_branch = initial_branches.current_branch.expect("应存在主分支");

    // 1. 测试已完全合并分支的安全删除（force = false 应当成功）
    // 从当前主分支创建 merged-feature，不检出，两分支指向相同 commit
    create_branch(&repo_path, "merged-feature", false).unwrap();
    let del_merged = delete_branch(&repo_path, "merged-feature", false);
    assert!(del_merged.is_ok(), "已合并分支应支持安全删除: {:?}", del_merged);

    // 2. 测试包含未合并提交的分支安全删除被阻断（force = false 应当拒绝，并返回未合并数量）
    // 创建 unmerged-feature 分支并切入
    create_branch(&repo_path, "unmerged-feature", true).unwrap();
    // 在该分支上进行两次独立提交
    fixture.write_file("feature_file1.txt", "feature content 1\n");
    fixture.commit_all("Feature commit 1");
    fixture.write_file("feature_file2.txt", "feature content 2\n");
    fixture.commit_all("Feature commit 2");

    // 切回主分支
    checkout_branch(&repo_path, &main_branch).unwrap();

    // 尝试以 force = false 安全删除 unmerged-feature，必须被拦截阻断并返回结构化 BranchNotMerged
    let del_unmerged_err = delete_branch(&repo_path, "unmerged-feature", false).unwrap_err();
    assert_eq!(del_unmerged_err.code, GitErrorCode::BranchNotMerged);

    // 验证返回信息中包含未合并警告以及提交计数 (2 个未合并提交)
    let err_msg = &del_unmerged_err.message;
    let err_details = del_unmerged_err.details.as_deref().unwrap_or("");
    assert!(
        err_msg.contains("包含") && err_msg.contains("未合并"),
        "错误消息应提示未合并提交: {}",
        err_msg
    );
    assert!(
        err_details.contains("UNMERGED_COUNT:2") || err_msg.contains("2 个未合并"),
        "错误信息必须明确标注包含 2 个未合并提交: msg={}, details={}",
        err_msg,
        err_details
    );

    // 3. 测试强制删除（force = true 应当成功）
    let del_force = delete_branch(&repo_path, "unmerged-feature", true);
    assert!(del_force.is_ok(), "强制删除未合并分支应当成功: {:?}", del_force);

    // 验证分支已被彻底删除
    let branches_after = get_branches(&repo_path).unwrap();
    assert!(
        !branches_after.local_branches.contains(&"unmerged-feature".to_string()),
        "unmerged-feature 分支已被成功删除，不应再存在于本地分支列表"
    );
}

