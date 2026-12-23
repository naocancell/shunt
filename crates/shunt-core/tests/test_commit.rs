mod common;
use common::TestRepoFixture;
use shunt_core::git::error::GitErrorCode;
use shunt_core::git::repo_manager::get_signature;
use shunt_core::git::staging_engine::{commit, stage_files};
use shunt_core::git::status_tracker::get_status;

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

#[test]
fn test_commit_without_author_uses_repo_config_identity() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("app.rs", "fn main() {}");
    stage_files(&fixture.path_str(), &["app.rs".to_string()]).unwrap();

    // 不传作者时必须使用仓库 git 配置身份（夹具配置为 Test Runner），绝不能是硬编码假名
    let result = commit(&fixture.path_str(), "feat: use config identity", None, None)
        .expect("提交应成功执行");
    assert_eq!(result.author_name, "Test Runner");
    assert_eq!(result.author_email, "test@shunt.internal");
}

#[test]
fn test_commit_with_blank_author_falls_back_to_repo_config() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("app.rs", "fn main() {}");
    stage_files(&fixture.path_str(), &["app.rs".to_string()]).unwrap();

    // 空白字符串作者同样回退到 git 配置，禁止产生空署名提交
    let result = commit(&fixture.path_str(), "feat: blank author", Some("   "), Some(""))
        .expect("提交应成功执行");
    assert_eq!(result.author_name, "Test Runner");
    assert_eq!(result.author_email, "test@shunt.internal");
}

#[test]
fn test_get_signature_reads_repo_config() {
    let fixture = TestRepoFixture::new();
    let sig = get_signature(&fixture.path_str()).expect("应成功读取提交身份");
    assert_eq!(sig.name, Some("Test Runner".to_string()));
    assert_eq!(sig.email, Some("test@shunt.internal".to_string()));
}
