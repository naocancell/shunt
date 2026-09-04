mod common;
use common::TestRepoFixture;
use my_git_backend::git::error::GitErrorCode;
use my_git_backend::git::repo_manager::{get_branches, open_repository};

#[test]
fn test_open_empty_repository() {
    let fixture = TestRepoFixture::new();
    let info = open_repository(&fixture.path_str()).expect("应成功打开空仓库");

    assert!(info.is_empty, "新仓库应为空");
    assert_eq!(info.head_commit_sha, None);
    assert!(!info.is_detached);
}

#[test]
fn test_open_repository_with_commit() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("README.md", "# Hello Git");
    let commit_oid = fixture.commit_all("Initial commit");

    let info = open_repository(&fixture.path_str()).expect("应成功打开有提交的仓库");
    assert!(!info.is_empty);
    assert_eq!(info.head_commit_sha, Some(commit_oid.to_string()));
    assert!(!info.is_detached);
}

#[test]
fn test_open_invalid_path() {
    let err = open_repository("C:/this/path/absolutely/does/not/exist").unwrap_err();
    assert_eq!(err.code, GitErrorCode::RepoNotFound);
}

#[test]
fn test_get_branches() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("main.txt", "main content");
    let head_oid = fixture.commit_all("Commit on main");

    // 创建 feature 分支
    let head_commit = fixture.repo.find_commit(head_oid).unwrap();
    fixture
        .repo
        .branch("feature-1", &head_commit, false)
        .expect("创建分支失败");

    let branches = get_branches(&fixture.path_str()).expect("应成功提取分支列表");
    assert!(branches.local_branches.len() >= 2);
    assert!(branches.local_branches.contains(&"feature-1".to_string()));
    assert!(branches.local_branch_items.iter().any(|b| b.name == "feature-1"));
}
