mod common;
use common::TestRepoFixture;
use git2::Signature;
use my_git_backend::git::graph_builder::{get_commit_details, get_commit_history};

#[test]
fn test_linear_commits_history() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("line.txt", "1\n");
    fixture.commit_all("Commit 1");

    fixture.write_file("line.txt", "1\n2\n");
    fixture.commit_all("Commit 2");

    fixture.write_file("line.txt", "1\n2\n3\n");
    let c3_oid = fixture.commit_all("Commit 3");

    let page = get_commit_history(&fixture.path_str(), 10, 0).unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.commits.len(), 3);
    assert_eq!(page.commits[0].sha, c3_oid.to_string());
    assert_eq!(page.commits[0].lane, 0);
    assert_eq!(page.commits[1].lane, 0);
    assert_eq!(page.commits[2].lane, 0);

    // 验证单个详情
    let detail = get_commit_details(&fixture.path_str(), &c3_oid.to_string()).unwrap();
    assert_eq!(detail.message, "Commit 3");
    assert_eq!(detail.changed_files.len(), 1);
    assert_eq!(detail.changed_files[0].path, "line.txt");
    assert_eq!(detail.total_additions, 1);
}

#[test]
fn test_branch_fork_and_merge_graph() {
    let fixture = TestRepoFixture::new();
    fixture.write_file("base.txt", "base");
    let base_oid = fixture.commit_all("Base commit");
    let base_commit = fixture.repo.find_commit(base_oid).unwrap();

    // 1. 创建 feature 分支并提交改动
    let _ = fixture.repo.branch("feature", &base_commit, false).unwrap();
    let mut feature_ref = fixture.repo.find_reference("refs/heads/feature").unwrap();
    let sig = Signature::now("Test Runner", "test@mygit.internal").unwrap();

    fixture.write_file("feature.txt", "feature content");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("feature.txt")).unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = fixture.repo.find_tree(tree_id).unwrap();

    let feat_commit_oid = fixture
        .repo
        .commit(
            None,
            &sig,
            &sig,
            "Feature commit",
            &tree,
            &[&base_commit],
        )
        .unwrap();
    feature_ref.set_target(feat_commit_oid, "move feature").unwrap();
    let feat_commit = fixture.repo.find_commit(feat_commit_oid).unwrap();

    // 2. main 分支上提交新改动
    fixture.write_file("main.txt", "main content");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("main.txt")).unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = fixture.repo.find_tree(tree_id).unwrap();

    let main_commit_oid = fixture
        .repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            "Main commit",
            &tree,
            &[&base_commit],
        )
        .unwrap();
    let main_commit = fixture.repo.find_commit(main_commit_oid).unwrap();

    // 3. 执行合并提交 (Merge main and feature)
    fixture.write_file("merge.txt", "merged");
    let mut index = fixture.repo.index().unwrap();
    index.add_path(std::path::Path::new("merge.txt")).unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = fixture.repo.find_tree(tree_id).unwrap();

    let merge_commit_oid = fixture
        .repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            "Merge branch feature into main",
            &tree,
            &[&main_commit, &feat_commit],
        )
        .unwrap();

    // 4. 查询图谱
    let page = get_commit_history(&fixture.path_str(), 10, 0).unwrap();
    assert_eq!(page.total, 4);

    let merge_node = page
        .commits
        .iter()
        .find(|c| c.sha == merge_commit_oid.to_string())
        .expect("合并提交应存在于图谱中");

    assert_eq!(merge_node.parent_shas.len(), 2);
    assert_eq!(merge_node.connections.len(), 2);
}
