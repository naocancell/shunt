#![allow(dead_code)]

use std::fs;
use git2::{Oid, Repository, Signature};
use tempfile::TempDir;

/// 基于 tempfile 隔离的测试 Git 仓库夹具
pub struct TestRepoFixture {
    pub temp_dir: TempDir,
    pub repo: Repository,
}

impl TestRepoFixture {
    /// 初始化一个全新的临时测试 Git 仓库，并配置好虚拟用户信息
    pub fn new() -> Self {
        let temp_dir = TempDir::new().expect("创建临时测试目录失败");
        let repo = Repository::init(temp_dir.path()).expect("初始化测试 Git 仓库失败");

        // 写入局部用户配置，避免污染或依赖系统全局配置
        let mut config = repo.config().expect("获取仓库配置失败");
        config.set_str("user.name", "Test Runner").unwrap();
        config.set_str("user.email", "test@shunt.internal").unwrap();

        Self { temp_dir, repo }
    }

    /// 获取仓库根目录路径字符串（规范化斜杠）
    pub fn path_str(&self) -> String {
        self.temp_dir
            .path()
            .to_string_lossy()
            .replace("\\\\?\\", "")
            .replace('\\', "/")
    }

    /// 向工作区写入指定相对路径的文件
    pub fn write_file(&self, relative_path: &str, content: &str) {
        let full = self.temp_dir.path().join(relative_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("创建父目录失败");
        }
        fs::write(full, content).expect("写入测试文件失败");
    }

    /// 写入二进制文件
    pub fn write_binary_file(&self, relative_path: &str, bytes: &[u8]) {
        let full = self.temp_dir.path().join(relative_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("创建父目录失败");
        }
        fs::write(full, bytes).expect("写入测试二进制文件失败");
    }

    /// 从工作区删除指定相对路径的文件
    pub fn remove_file(&self, relative_path: &str) {
        let full = self.temp_dir.path().join(relative_path);
        if full.exists() {
            fs::remove_file(full).expect("删除测试文件失败");
        }
    }

    /// 读取工作区文件内容
    pub fn read_file(&self, relative_path: &str) -> String {
        let full = self.temp_dir.path().join(relative_path);
        fs::read_to_string(full).expect("读取测试文件失败")
    }

    /// 辅助方法：快速暂存并提交当前所有修改
    pub fn commit_all(&self, message: &str) -> Oid {
        let mut index = self.repo.index().unwrap();
        index
            .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        index.update_all(["*"].iter(), None).unwrap();
        index.write().unwrap();

        let tree_id = index.write_tree().unwrap();
        let tree = self.repo.find_tree(tree_id).unwrap();
        let sig = Signature::now("Test Runner", "test@shunt.internal").unwrap();

        let head_commit = self
            .repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok());

        let mut parents = Vec::new();
        if let Some(ref p) = head_commit {
            parents.push(p);
        }

        self.repo
            .commit(Some("HEAD"), &sig, &sig, message, &tree, &parents)
            .unwrap()
    }
}
