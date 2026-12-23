mod common;
use common::TestRepoFixture;
use shunt_core::git::staging_engine::{
    discard_changes, stage_all, stage_files, unstage_all, unstage_files,
};
use shunt_core::git::status_tracker::get_status;

#[test]
fn test_stage_single_and_batch() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("file1.txt", "content 1");
    fixture.write_file("file2.txt", "content 2");
    fixture.write_file("file3.txt", "content 3");

    // 仅暂存 file1.txt
    let status = stage_files(&fixture.path_str(), &["file1.txt".to_string()]).unwrap();
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.staged[0].path, "file1.txt");
    assert_eq!(status.untracked.len(), 2);

    // 批量暂存 file2.txt 和 file3.txt
    let status = stage_files(
        &fixture.path_str(),
        &["file2.txt".to_string(), "file3.txt".to_string()],
    )
    .unwrap();
    assert_eq!(status.staged.len(), 3);
    assert_eq!(status.untracked.len(), 0);
}

#[test]
fn test_stage_all_and_unstage_all() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("a.txt", "aaa");
    fixture.write_file("b.txt", "bbb");
    fixture.commit_all("Initial commit");

    fixture.write_file("a.txt", "aaa modified");
    fixture.write_file("c.txt", "ccc untracked");

    // 全部暂存
    let status = stage_all(&fixture.path_str()).unwrap();
    assert_eq!(status.staged.len(), 2);
    assert!(status.unstaged.is_empty());
    assert!(status.untracked.is_empty());

    // 全部撤销暂存
    let status = unstage_all(&fixture.path_str()).unwrap();
    assert!(status.staged.is_empty());
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.untracked.len(), 1);
}

#[test]
fn test_unstage_before_initial_commit() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("init.txt", "first file");

    // 暂存
    stage_files(&fixture.path_str(), &["init.txt".to_string()]).unwrap();
    let status = get_status(&fixture.path_str()).unwrap();
    assert_eq!(status.staged.len(), 1);

    // 在无 HEAD 情况下取消暂存
    let status = unstage_files(&fixture.path_str(), &["init.txt".to_string()]).unwrap();
    assert!(status.staged.is_empty(), "暂存区应被清空");
    assert_eq!(status.untracked.len(), 1, "文件应安全降级回未跟踪状态");
    assert_eq!(status.untracked[0].path, "init.txt");
}

#[test]
fn test_discard_changes() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("saved.txt", "original content\n");
    fixture.commit_all("Commit saved.txt");

    // 修改已跟踪文件
    fixture.write_file("saved.txt", "bad modification\n");
    // 新建未跟踪文件
    fixture.write_file("garbage.txt", "temporary file");

    let status = get_status(&fixture.path_str()).unwrap();
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.untracked.len(), 1);

    // 丢弃变更
    let status = discard_changes(
        &fixture.path_str(),
        &["saved.txt".to_string(), "garbage.txt".to_string()],
    )
    .unwrap();

    assert!(status.is_clean, "丢弃后工作区应恢复干净");
    assert_eq!(
        fixture.read_file("saved.txt").replace("\r\n", "\n"),
        "original content\n",
        "已跟踪文件应还原为提交内容"
    );
    assert!(
        !fixture.temp_dir.path().join("garbage.txt").exists(),
        "未跟踪文件应被物理移除"
    );
}

#[test]
fn test_discard_and_stage_rejects_absolute_path_and_traversal() {
    let fixture = TestRepoFixture::new();
    let outside_dir = tempfile::tempdir().unwrap();
    let outside_file = outside_dir.path().join("do_not_delete.txt");
    std::fs::write(&outside_file, "vital content").unwrap();

    let outside_path_str = outside_file.to_string_lossy().to_string();

    // 1. 尝试对仓库外绝对路径执行 discard_changes
    let res = discard_changes(&fixture.path_str(), &[outside_path_str.clone()]);
    assert!(res.is_err(), "绝对路径必须被拒绝");
    assert!(
        outside_file.exists(),
        "外部文件绝对不能被删除！P0-1 漏洞防线有效"
    );

    // 2. 尝试使用 ../ 目录穿越执行 discard_changes
    let res_traversal = discard_changes(&fixture.path_str(), &["../outside.txt".to_string()]);
    assert!(res_traversal.is_err(), "父目录穿越必须被拒绝");

    // 3. 尝试使用空字节或根目录自毁执行 discard_changes
    assert!(discard_changes(&fixture.path_str(), &[".".to_string()]).is_err());
    assert!(discard_changes(&fixture.path_str(), &["evil\0.txt".to_string()]).is_err());

    // 4. 对 stage_files 也执行绝对路径安全校验
    let res_stage = stage_files(&fixture.path_str(), &[outside_path_str]);
    assert!(res_stage.is_err(), "stage_files 必须拒绝绝对路径");
}

