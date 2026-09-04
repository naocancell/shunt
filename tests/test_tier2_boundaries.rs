//! Tier 2 极端边界与容错测试集 (Boundary & Corner Cases)
//! 覆盖 Untracked、Deleted、Binary、Empty Commit、Detached HEAD、Initial Commit 无 HEAD 等极端工况

use std::fs;
use std::process::Command;
use tempfile::TempDir;

use my_git_backend::commands::{
    commit, get_file_diff, get_status, open_repository, stage_all, stage_files, unstage_files,
};
use my_git_backend::git::error::GitErrorCode;
use my_git_backend::git::types::FileDeltaStatus;

struct BoundarySandbox {
    pub dir: TempDir,
    pub path_str: String,
}

impl BoundarySandbox {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let path_str = dir.path().to_string_lossy().replace('\\', "/");
        Command::new("git")
            .arg("init")
            .arg(&path_str)
            .status()
            .unwrap();
        Command::new("git")
            .args(&["config", "user.name", "Boundary Tester"])
            .current_dir(&path_str)
            .status()
            .unwrap();
        Command::new("git")
            .args(&["config", "user.email", "boundary@mygit.internal"])
            .current_dir(&path_str)
            .status()
            .unwrap();
        Command::new("git")
            .args(&["config", "core.quotepath", "false"])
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

    fn write_binary(&self, rel: &str, bytes: &[u8]) {
        let full = self.dir.path().join(rel);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(full, bytes).unwrap();
    }
}

// ---------------------------------------------------------------------------
// 1. Untracked 场景极端工况：0 字节空文件与深层目录与特殊字符路径
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_zero_byte_and_deep_directory() {
    let sb = BoundarySandbox::new();
    // 0 字节文件
    sb.write("zero_byte.txt", "");
    // 深层嵌套目录
    sb.write("a/b/c/d/e/deep.txt", "deep nested content\n");
    // 中文字符与空格路径
    sb.write("测试 资料 (2026).txt", "中文内容测试\n");

    let status = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(status.untracked.len(), 3);

    // 针对 0 字节文件请求 Diff 不得崩溃
    let zero_diff = get_file_diff(
        Some(sb.path_str.clone()),
        None,
        Some("zero_byte.txt".to_string()),
        false,
    )
    .await
    .unwrap();
    assert!(!zero_diff.is_binary);

    // 针对中文路径全量暂存
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    let st_staged = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(st_staged.staged.len(), 3);
    assert!(st_staged.staged.iter().any(|f| f.path == "测试 资料 (2026).txt"));
}

// ---------------------------------------------------------------------------
// 2. Binary 场景：PNG/二进制文件安全识别与文本噪点防御
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_binary_file_defense() {
    let sb = BoundarySandbox::new();
    // 伪装 PNG 文件头二进制数据
    let png_header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01";
    sb.write_binary("logo.png", png_header);

    let diff = get_file_diff(
        Some(sb.path_str.clone()),
        None,
        Some("logo.png".to_string()),
        false,
    )
    .await
    .unwrap();

    assert!(diff.is_binary, "PNG 包含 NULL/非文本字节必须标记为 is_binary");
    assert!(diff.hunks.is_empty(), "二进制文件的 Hunk 必须为空列表");
}

// ---------------------------------------------------------------------------
// 3. Empty Commit 拦截：空暂存区与空提交信息
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_empty_commit_prevention() {
    let sb = BoundarySandbox::new();
    // 建立基准提交以建立 HEAD
    sb.write("init.txt", "init\n");
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    commit(Some(sb.path_str.clone()), None, "init".to_string(), None, None).await.unwrap();

    // 1. 无任何暂存变动时直接提交
    let err_empty_index = commit(
        Some(sb.path_str.clone()),
        None,
        "trying to commit nothing".to_string(),
        None,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(err_empty_index.code, GitErrorCode::EmptyIndex);

    // 2. 暂存了文件，但提交说明全为空格
    sb.write("file.txt", "content\n");
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    let err_empty_msg = commit(
        Some(sb.path_str.clone()),
        None,
        "   \n\t  \r  ".to_string(),
        None,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(err_empty_msg.code, GitErrorCode::EmptyCommitMessage);
}

// ---------------------------------------------------------------------------
// 4. Initial Commit (No HEAD) 极端工况：初次提交前取消暂存
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_unstage_before_initial_commit() {
    let sb = BoundarySandbox::new();
    sb.write("first.txt", "hello initial\n");
    // 暂存该文件
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    let st1 = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(st1.staged.len(), 1);

    // 在无 HEAD 情况下调用 unstage_files
    unstage_files(
        Some(sb.path_str.clone()),
        None,
        vec!["first.txt".to_string()],
    )
    .await
    .expect("在尚无任何提交时 unstage 必须优雅处理且不 panic");

    let st2 = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(st2.staged.len(), 0, "文件应从暂存区成功剔除");
    assert_eq!(st2.untracked.len(), 1, "文件在工作区安全降级为 untracked");
}

// ---------------------------------------------------------------------------
// 5. Deleted 场景极端工况：工作区物理删除 vs 暂存区删除
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_workdir_deleted_and_stage_deletion() {
    let sb = BoundarySandbox::new();
    sb.write("to_delete.txt", "will be deleted\n");
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    commit(Some(sb.path_str.clone()), None, "add file".to_string(), None, None).await.unwrap();

    // 物理删除
    fs::remove_file(sb.dir.path().join("to_delete.txt")).unwrap();
    let st1 = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(st1.unstaged.len(), 1);
    assert_eq!(st1.unstaged[0].status, FileDeltaStatus::Deleted);

    // 暂存删除操作
    stage_files(Some(sb.path_str.clone()), None, vec!["to_delete.txt".to_string()]).await.unwrap();
    let st2 = get_status(Some(sb.path_str.clone()), None).await.unwrap();
    assert_eq!(st2.unstaged.len(), 0);
    assert_eq!(st2.staged.len(), 1);
    assert_eq!(st2.staged[0].status, FileDeltaStatus::Deleted);
}

// ---------------------------------------------------------------------------
// 6. Detached HEAD 场景识别
// ---------------------------------------------------------------------------
#[tokio::test]
async fn test_boundary_detached_head_detection() {
    let sb = BoundarySandbox::new();
    sb.write("base.txt", "base\n");
    stage_all(Some(sb.path_str.clone()), None).await.unwrap();
    let c1 = commit(Some(sb.path_str.clone()), None, "c1".to_string(), None, None).await.unwrap();

    // 检出具体的 commit SHA 触发 detached HEAD
    Command::new("git")
        .args(&["checkout", &c1.sha])
        .current_dir(&sb.path_str)
        .status()
        .unwrap();

    let info = open_repository(Some(sb.path_str.clone()), None).await.unwrap();
    assert!(info.is_detached, "直接检出 Commit SHA 必须处于 detached 状态");
    assert!(info.current_branch.is_none(), "游离状态下当前分支名应为 None");
}
