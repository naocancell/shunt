mod common;
use common::TestRepoFixture;
use my_git_backend::git::diff_generator::get_file_diff;
use my_git_backend::git::staging_engine::stage_files;
use my_git_backend::git::types::DiffLineType;

#[test]
fn test_workdir_unified_diff() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("doc.txt", "line 1\nline 2\nline 3\n");
    fixture.commit_all("Commit doc.txt");

    // 修改文件：删除 line 2，新增 line 2 modified 和 line 4
    fixture.write_file("doc.txt", "line 1\nline 2 modified\nline 3\nline 4\n");

    let diff = get_file_diff(&fixture.path_str(), "doc.txt", false).unwrap();
    assert!(!diff.is_binary);
    assert_eq!(diff.file_path, "doc.txt");
    assert!(diff.additions >= 2);
    assert!(diff.deletions >= 1);
    assert!(!diff.hunks.is_empty());

    let hunk = &diff.hunks[0];
    assert!(hunk.lines.iter().any(|l| l.line_type == DiffLineType::Deletion && l.content.contains("line 2")));
    assert!(hunk.lines.iter().any(|l| l.line_type == DiffLineType::Addition && l.content.contains("line 2 modified")));
    assert!(hunk.lines.iter().any(|l| l.line_type == DiffLineType::Addition && l.content.contains("line 4")));
}

#[test]
fn test_staged_unified_diff() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("data.txt", "alpha\nbeta\n");
    fixture.commit_all("Commit data.txt");

    fixture.write_file("data.txt", "alpha\nbeta\ngamma\n");
    stage_files(&fixture.path_str(), &["data.txt".to_string()]).unwrap();

    let diff = get_file_diff(&fixture.path_str(), "data.txt", true).unwrap();
    assert!(!diff.is_binary);
    assert_eq!(diff.additions, 1);
    assert_eq!(diff.deletions, 0);

    let hunk = &diff.hunks[0];
    assert!(hunk.lines.iter().any(|l| l.line_type == DiffLineType::Addition && l.content.contains("gamma")));
}

#[test]
fn test_binary_file_safety() {
    let fixture = TestRepoFixture::new();
    // 写入包含 null byte 的二进制伪图片文件
    let binary_bytes: [u8; 12] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x01, 0x02, 0x03];
    fixture.write_binary_file("image.png", &binary_bytes);
    fixture.commit_all("Commit image.png");

    let updated_bytes: [u8; 13] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x01, 0x02, 0x03, 0xFF];
    fixture.write_binary_file("image.png", &updated_bytes);

    let diff = get_file_diff(&fixture.path_str(), "image.png", false).unwrap();
    assert!(diff.is_binary, "应识别为二进制文件，防止解析文本乱码");
    assert!(diff.hunks.is_empty());
}
