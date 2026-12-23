mod common;
use common::TestRepoFixture;
use shunt_core::git::error::GitErrorCode;
use shunt_core::git::repo_manager::{get_branches, open_repository};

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

#[test]
fn test_branch_ahead_behind_against_remote_tracking_ref() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("main.txt", "v1");
    let oid_a = fixture.commit_all("A");

    // 从 A 切出 feature 分支
    let commit_a = fixture.repo.find_commit(oid_a).unwrap();
    fixture.repo.branch("feature", &commit_a, false).unwrap();

    // main 继续提交 B
    fixture.write_file("main.txt", "v2");
    let oid_b = fixture.commit_all("B");

    // feature 切出提交 C（与 B 分叉）
    fixture.repo.set_head("refs/heads/feature").unwrap();
    fixture.write_file("main.txt", "v3");
    fixture.commit_all("C");

    // 模拟上次 fetch 的远端状态：origin/feature 指向 B（本地 feature 落后 1、超前 1）
    fixture
        .repo
        .reference("refs/remotes/origin/feature", oid_b, true, "simulate fetch")
        .unwrap();

    let branches = get_branches(&fixture.path_str()).expect("应成功提取分支列表");
    let feature = branches
        .local_branch_items
        .iter()
        .find(|b| b.name == "feature")
        .expect("应包含 feature 分支条目");
    assert_eq!(feature.upstream, Some("origin/feature".to_string()));
    assert_eq!(feature.ahead, 1);
    assert_eq!(feature.behind, 1);

    // 无上游关联的分支应保守返回 0
    let main = branches
        .local_branch_items
        .iter()
        .find(|b| b.name != "feature")
        .expect("应包含主分支条目");
    assert_eq!(main.upstream, None);
    assert_eq!(main.ahead, 0);
    assert_eq!(main.behind, 0);
}
