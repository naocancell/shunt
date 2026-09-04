mod common;
use common::TestRepoFixture;
use my_git_backend::git::staging_engine::stage_files;
use my_git_backend::git::status_tracker::get_status;
use my_git_backend::git::types::FileDeltaStatus;

#[test]
fn test_clean_repo_status() {
    let fixture = TestRepoFixture::new();
    let status = get_status(&fixture.path_str()).expect("应成功获取状态");
    assert!(status.is_clean);
    assert!(status.staged.is_empty());
    assert!(status.unstaged.is_empty());
    assert!(status.untracked.is_empty());
}

#[test]
fn test_untracked_and_modified_status() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("tracked.txt", "initial line\n");
    fixture.commit_all("Commit tracked.txt");

    // 修改已跟踪文件，同时新建未跟踪文件
    fixture.write_file("tracked.txt", "initial line\nsecond line\n");
    fixture.write_file("untracked.txt", "untracked file content");

    let status = get_status(&fixture.path_str()).expect("应成功获取状态");
    assert!(!status.is_clean);

    assert_eq!(status.untracked.len(), 1);
    assert_eq!(status.untracked[0].path, "untracked.txt");
    assert_eq!(status.untracked[0].status, FileDeltaStatus::Untracked);

    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.unstaged[0].path, "tracked.txt");
    assert_eq!(status.unstaged[0].status, FileDeltaStatus::Modified);
}

#[test]
fn test_dual_state_file() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("dual.txt", "v1\n");
    fixture.commit_all("Commit v1");

    // 修改并暂存
    fixture.write_file("dual.txt", "v2\n");
    stage_files(&fixture.path_str(), &["dual.txt".to_string()]).expect("暂存 dual.txt 失败");

    // 工作区再次修改
    fixture.write_file("dual.txt", "v3\n");

    let status = get_status(&fixture.path_str()).expect("应成功获取状态");

    // 应该同时存在于 staged 和 unstaged 列表中
    let staged_item = status.staged.iter().find(|i| i.path == "dual.txt");
    let unstaged_item = status.unstaged.iter().find(|i| i.path == "dual.txt");

    assert!(staged_item.is_some(), "dual.txt 应在 staged 列表中");
    assert!(unstaged_item.is_some(), "dual.txt 应在 unstaged 列表中");
    assert_eq!(staged_item.unwrap().status, FileDeltaStatus::Modified);
    assert_eq!(unstaged_item.unwrap().status, FileDeltaStatus::Modified);
}

#[test]
fn test_deleted_file_in_workdir() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("to_delete.txt", "some content");
    fixture.commit_all("Commit to_delete.txt");

    // 物理删除
    fixture.remove_file("to_delete.txt");

    let status = get_status(&fixture.path_str()).expect("应成功获取状态");
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.unstaged[0].path, "to_delete.txt");
    assert_eq!(status.unstaged[0].status, FileDeltaStatus::Deleted);
}
