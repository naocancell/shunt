mod common;
use common::TestRepoFixture;
use my_git_backend::git::error::GitErrorCode;
use my_git_backend::git::staging_engine::{commit, stage_files};
use my_git_backend::git::status_tracker::get_status;

#[test]
fn test_empty_commit_message_prevention() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("test.txt", "content");
    stage_files(&fixture.path_str(), &["test.txt".to_string()]).unwrap();

    let err = commit(&fixture.path_str(), "   ", None, None).unwrap_err();
    assert_eq!(err.code, GitErrorCode::EmptyCommitMessage);
}

#[test]
fn test_empty_index_prevention() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("file.txt", "init");
    fixture.commit_all("First commit");

    // 没有任何暂存文件直接提交
    let err = commit(&fixture.path_str(), "Second commit", None, None).unwrap_err();
    assert_eq!(err.code, GitErrorCode::EmptyIndex);
}

#[test]
fn test_initial_empty_commit_prevention() {
    let fixture = TestRepoFixture::new();

    // 全新空仓库直接提交（未暂存任何文件）
    let err = commit(&fixture.path_str(), "Initial empty commit", None, None).unwrap_err();
    assert_eq!(err.code, GitErrorCode::EmptyIndex);
}

#[test]
fn test_atomic_commit_workflow() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("app.rs", "fn main() {}");
    stage_files(&fixture.path_str(), &["app.rs".to_string()]).unwrap();

    let result = commit(
        &fixture.path_str(),
        "feat: initial rust entry",
        Some("Dev"),
        Some("dev@example.com"),
    )
    .expect("提交应成功执行");

    assert_eq!(result.summary, "feat: initial rust entry");
    assert_eq!(result.author_name, "Dev");
    assert_eq!(result.author_email, "dev@example.com");
    assert!(!result.sha.is_empty());

    let status = get_status(&fixture.path_str()).unwrap();
    assert!(status.is_clean, "提交后暂存区与工作区应完全干净");
}
