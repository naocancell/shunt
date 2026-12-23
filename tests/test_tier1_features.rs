//! Tier 1 核心功能特性覆盖测试集 (Feature Coverage)
//! 严格覆盖 F01 ~ F10 特性

use std::fs;
use std::process::Command;
use tempfile::TempDir;

use shunt_core::commands::{
    commit, discard_changes, get_branches, get_commit_history, get_file_diff,
    get_status, open_repository, stage_all, stage_files, unstage_all, unstage_files,
};
use shunt_core::git::error::GitErrorCode;

struct Fixture {
    pub dir: TempDir,
    pub path_str: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let path_str = dir.path().to_string_lossy().replace('\\', "/");
        Command::new("git")
            .arg("init")
            .arg(&path_str)
            .status()
            .unwrap();
        Command::new("git")
            .args(&["config", "user.name", "Tester"])
            .current_dir(&path_str)
            .status()
            .unwrap();
        Command::new("git")
            .args(&["config", "user.email", "tester@shunt.internal"])
            .current_dir(&path_str)
            .status()
            .unwrap();
        Self { dir, path_str }
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.dir.path().join(rel);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(full, content).unwrap();
    }
}

// ---------------------------------------------------------------------------
// F01: 本地仓库打开与验证
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f01_open_valid_repository() {
    let fix = Fixture::new();
    let info = open_repository(fix.path_str.clone()).await.unwrap();
    assert!(info.is_empty);
    assert!(!info.is_detached);
    assert!(!info.name.is_empty());
}

#[tokio::test]
async fn test_f01_open_non_existent_path() {
    let err = open_repository("Z:/definitely/non_existent/path".to_string())
        .await
        .unwrap_err();
    assert_eq!(err.code, GitErrorCode::RepoNotFound);
}

#[tokio::test]
async fn test_f01_open_non_git_folder() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().to_string_lossy().replace('\\', "/");
    let err = open_repository(path).await.unwrap_err();
    assert_eq!(err.code, GitErrorCode::InvalidGitRepo);
}

// ---------------------------------------------------------------------------
// F02: 分支枚举与 HEAD 追踪
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f02_branch_enumeration_and_head() {
    let fix = Fixture::new();
    fix.write("init.txt", "init\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "init".to_string(), None, None, None).await.unwrap();

    let history = get_commit_history(fix.path_str.clone(), Some(1), Some(0), None, None, None, None).await.unwrap();
    let c1_sha = history.commits[0].sha.clone();

    // 创建新分支
    Command::new("git")
        .args(&["branch", "feat-alpha"])
        .current_dir(&fix.path_str)
        .status()
        .unwrap();

    let list = get_branches(fix.path_str.clone()).await.unwrap();
    assert_eq!(list.local_branches.len(), 2);
    assert!(list.local_branches.iter().any(|b| b == "feat-alpha"));
    assert!(list.local_branch_items.iter().any(|b| b.name == "feat-alpha" && b.target_commit_sha.as_deref() == Some(&c1_sha)));
}

// ---------------------------------------------------------------------------
// F03: 内存级工作区扫描
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f03_clean_and_dirty_scanning() {
    let fix = Fixture::new();
    let st1 = get_status(fix.path_str.clone()).await.unwrap();
    assert!(st1.is_clean);

    fix.write("mod.rs", "pub mod test;\n");
    let st2 = get_status(fix.path_str.clone()).await.unwrap();
    assert!(!st2.is_clean);
    assert_eq!(st2.untracked.len(), 1);
    assert_eq!(st2.untracked[0].path, "mod.rs");
}

// ---------------------------------------------------------------------------
// F04: 三态变更分类 (Staged, Unstaged, Untracked)
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f04_tri_state_isolation() {
    let fix = Fixture::new();
    fix.write("tracked.txt", "version 1\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "commit tracked".to_string(), None, None, None).await.unwrap();

    // 1. 修改已跟踪文件 (进入 unstaged)
    fix.write("tracked.txt", "version 2\n");
    // 2. 新增未跟踪文件 (进入 untracked)
    fix.write("new_file.txt", "brand new\n");
    // 3. 暂存新文件 (进入 staged)
    stage_files(fix.path_str.clone(), vec!["new_file.txt".to_string()]).await.unwrap();

    let st = get_status(fix.path_str.clone()).await.unwrap();
    assert_eq!(st.unstaged.len(), 1, "tracked.txt 应该在 unstaged");
    assert_eq!(st.staged.len(), 1, "new_file.txt 应该在 staged");
    assert_eq!(st.untracked.len(), 0);
}

// ---------------------------------------------------------------------------
// F05 & F06: 单文件与批量 Stage / Unstage
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f05_f06_stage_unstage_workflows() {
    let fix = Fixture::new();
    fix.write("a.txt", "a\n");
    fix.write("b.txt", "b\n");
    fix.write("c.txt", "c\n");

    // 单文件暂存 a
    stage_files(fix.path_str.clone(), vec!["a.txt".to_string()]).await.unwrap();
    let st = get_status(fix.path_str.clone()).await.unwrap();
    assert_eq!(st.staged.len(), 1);
    assert_eq!(st.untracked.len(), 2);

    // 全量暂存
    stage_all(fix.path_str.clone()).await.unwrap();
    let st2 = get_status(fix.path_str.clone()).await.unwrap();
    assert_eq!(st2.staged.len(), 3);
    assert_eq!(st2.untracked.len(), 0);

    // 单文件撤销暂存 b
    unstage_files(fix.path_str.clone(), vec!["b.txt".to_string()]).await.unwrap();
    let st3 = get_status(fix.path_str.clone()).await.unwrap();
    assert_eq!(st3.staged.len(), 2);
    assert_eq!(st3.untracked.len(), 1);

    // 全量撤销暂存
    unstage_all(fix.path_str.clone()).await.unwrap();
    let st4 = get_status(fix.path_str.clone()).await.unwrap();
    assert_eq!(st4.staged.len(), 0);
    assert_eq!(st4.untracked.len(), 3);
}

// ---------------------------------------------------------------------------
// F07: 丢弃工作区变动
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f07_discard_changes_safe_restore() {
    let fix = Fixture::new();
    fix.write("persist.txt", "original text\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "c1".to_string(), None, None, None).await.unwrap();

    // 篡改工作区
    fix.write("persist.txt", "bad corrupt text\n");
    // 新增一个未跟踪垃圾文件
    fix.write("trash.tmp", "junk\n");

    discard_changes(
        fix.path_str.clone(),
        vec!["persist.txt".to_string(), "trash.tmp".to_string()],
    )
    .await
    .unwrap();

    let content = fs::read_to_string(fix.dir.path().join("persist.txt")).unwrap();
    assert_eq!(content.replace("\r\n", "\n"), "original text\n", "已修改文件应被恢复");
    assert!(!fix.dir.path().join("trash.tmp").exists(), "未跟踪文件应被移除");
}

// ---------------------------------------------------------------------------
// F08: 原子提交创建与 SHA 验证
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f08_commit_atomicity() {
    let fix = Fixture::new();
    fix.write("step1.txt", "1\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(
        fix.path_str.clone(),
        "feat: atomic test\n\nDetailed multiline description".to_string(),
        Some("Custom Author".to_string()),
        Some("custom@shunt.internal".to_string()),
        None,
    )
    .await
    .unwrap();

    let history = get_commit_history(fix.path_str.clone(), Some(1), Some(0), None, None, None, None).await.unwrap();
    let c = &history.commits[0];

    assert_eq!(c.author_name, "Custom Author");
    assert_eq!(c.author_email, "custom@shunt.internal");
    assert_eq!(c.summary, "feat: atomic test");
    assert!(c.message.contains("Detailed multiline description"));
}

// ---------------------------------------------------------------------------
// F09: Unified Diff 生成引擎
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f09_diff_hunks_and_lines() {
    let fix = Fixture::new();
    fix.write("code.py", "line 1\nline 2\nline 3\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "c1".to_string(), None, None, None).await.unwrap();

    // 修改第二行并新增第四行
    fix.write("code.py", "line 1\nline 2 modified\nline 3\nline 4 added\n");

    let diff = get_file_diff(
        fix.path_str.clone(),
        "code.py".to_string(),
        false,
        None,
        None,
    )
    .await
    .unwrap();

    assert!(!diff.is_binary);
    assert_eq!(diff.deletions, 1);
    assert_eq!(diff.additions, 2);
    assert!(!diff.hunks.is_empty());
}

// ---------------------------------------------------------------------------
// F10: 确定性提交图谱与车道分配
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_f10_graph_and_lane_allocation() {
    let fix = Fixture::new();
    fix.write("f.txt", "base\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "c1".to_string(), None, None, None).await.unwrap();

    fix.write("f.txt", "base + 2\n");
    stage_all(fix.path_str.clone()).await.unwrap();
    commit(fix.path_str.clone(), "c2".to_string(), None, None, None).await.unwrap();

    let history = get_commit_history(fix.path_str.clone(), Some(10), Some(0), None, None, None, None)
        .await
        .unwrap();
    assert_eq!(history.total, 2);
    assert_eq!(history.commits.len(), 2);
    assert_eq!(history.commits[0].lane, 0);
    assert_eq!(history.commits[1].lane, 0);
}
