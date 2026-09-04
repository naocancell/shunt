use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::repo_manager;
use crate::git::types::RepositoryInfo;

/// 扫描时跳过的目录名（构建产物与依赖，扫描无意义且耗时）
const SKIP_DIRS: &[&str] = &[
    "node_modules", "target", ".vscode", ".idea", "__pycache__", ".next", "dist", "build",
];

/// 扫描单个根目录下所有 Git 仓库（一层子目录即候选，命中 .git 即收录，不再下钻）
///
/// - `root_path`: 用户选择的工作区/文件夹根目录
/// - `max_depth`: 最大下钻深度（默认 3，钳制 1..=6），防止全盘扫描卡死
pub fn scan_repositories(root_path: &str, max_depth: Option<u8>) -> Result<Vec<RepositoryInfo>, GitError> {
    let root = Path::new(root_path);
    if !root.exists() {
        return Err(GitError::new(
            GitErrorCode::RepoNotFound,
            format!("扫描路径不存在: {}", root_path),
        ));
    }
    if !root.is_dir() {
        return Err(GitError::new(
            GitErrorCode::InvalidGitRepo,
            format!("扫描路径不是目录: {}", root_path),
        ));
    }

    let depth_limit = max_depth.unwrap_or(3).clamp(1, 6) as usize;
    let mut results: Vec<RepositoryInfo> = Vec::new();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(root.to_path_buf(), 0)]);

    while let Some((dir, depth)) = queue.pop_front() {
        // 1. 当前目录本身是仓库？命中则收录且不再下钻
        if dir.join(".git").exists() {
            if let Ok(info) = repo_manager::open_repository(dir.to_string_lossy().as_ref()) {
                results.push(info);
            }
            continue;
        }
        // 2. 超深则停止
        if depth >= depth_limit {
            continue;
        }
        // 3. 枚举一层子目录
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.is_symlink() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                // 跳过隐藏目录（.git 除外已在上一步处理）与构建产物目录
                if name.starts_with('.') {
                    continue;
                }
                if SKIP_DIRS.contains(&name) {
                    continue;
                }
            }
            queue.push_back((path, depth + 1));
        }
        // 4. 封顶保护：最多返回 200 个，避免超大工作区拖慢前端
        if results.len() >= 200 {
            break;
        }
    }

    results.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_empty_dir_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let out = scan_repositories(dir.path().to_string_lossy().as_ref(), Some(2)).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn scan_finds_nested_repos() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["repo-a", "repo-b", "not-a-repo"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        git2::Repository::init(dir.path().join("repo-a")).unwrap();
        git2::Repository::init(dir.path().join("repo-b")).unwrap();
        let out = scan_repositories(dir.path().to_string_lossy().as_ref(), Some(2)).unwrap();
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn scan_missing_path_errors() {
        let err = scan_repositories("C:/__definitely_not_exist_xyz__", Some(2)).unwrap_err();
        assert_eq!(err.code, GitErrorCode::RepoNotFound);
    }
}
