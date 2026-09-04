use std::path::Path;
use git2::{BranchType, Repository};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{BranchItem, BranchList, RepositoryInfo};

/// 打开并解析指定本地路径的 Git 仓库元数据
pub fn open_repository(repo_path: &str) -> Result<RepositoryInfo, GitError> {
    let path = Path::new(repo_path);
    if !path.exists() {
        return Err(GitError::new(
            GitErrorCode::RepoNotFound,
            format!("指定路径不存在: {}", repo_path),
        ));
    }

    // 尝试直接打开或向上查找 .git 仓库
    let repo = Repository::discover(path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("无法识别为合法的 Git 仓库: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    // 获取标准绝对工作区路径
    let canonical_path = if let Some(workdir) = repo.workdir() {
        workdir
            .canonicalize()
            .unwrap_or_else(|_| workdir.to_path_buf())
    } else {
        repo.path()
            .canonicalize()
            .unwrap_or_else(|_| repo.path().to_path_buf())
    };

    let path_str = canonical_path
        .to_string_lossy()
        .replace("\\\\?\\", "")
        .replace('\\', "/");

    let repo_name = canonical_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repository")
        .to_string();

    let is_empty = repo.is_empty().unwrap_or(false);
    let is_detached = repo.head_detached().unwrap_or(false);

    let (current_branch, head_commit_sha) = match repo.head() {
        Ok(head_ref) => {
            let branch = if is_detached {
                None
            } else {
                head_ref.shorthand().map(|s| s.to_string())
            };
            let sha = head_ref
                .target()
                .or_else(|| head_ref.peel_to_commit().ok().map(|c| c.id()))
                .map(|oid| oid.to_string());
            (branch, sha)
        }
        Err(_) => {
            // 空仓库或初始分支尚未有任何 Commit（Unborn HEAD）
            let branch = repo
                .find_reference("HEAD")
                .ok()
                .and_then(|r| r.symbolic_target().map(|s| {
                    s.strip_prefix("refs/heads/").unwrap_or(s).to_string()
                }));
            (branch, None)
        }
    };

    Ok(RepositoryInfo {
        path: path_str,
        name: repo_name,
        current_branch,
        head_commit_sha,
        is_detached,
        is_empty,
    })
}

/// 提取指定仓库中的全部本地与远程分支列表
pub fn get_branches(repo_path: &str) -> Result<BranchList, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    // 获取当前检出分支名
    let is_detached = repo.head_detached().unwrap_or(false);
    let current_branch_name = if is_detached {
        None
    } else {
        repo.head()
            .ok()
            .and_then(|h| h.shorthand().map(|s| s.to_string()))
            .or_else(|| {
                repo.find_reference("HEAD")
                    .ok()
                    .and_then(|r| r.symbolic_target().map(|s| {
                        s.strip_prefix("refs/heads/").unwrap_or(s).to_string()
                    }))
            })
    };

    let mut local_branches = Vec::new();
    let mut remote_branches = Vec::new();
    let mut local_branch_items = Vec::new();

    // 1. 遍历本地分支
    if let Ok(branches) = repo.branches(Some(BranchType::Local)) {
        for (branch, _) in branches.flatten() {
            let name = branch
                .name()
                .ok()
                .flatten()
                .unwrap_or("unknown")
                .to_string();
            let is_current = current_branch_name.as_deref() == Some(&name);
            let target_commit_sha = branch
                .get()
                .target()
                .or_else(|| branch.get().peel_to_commit().ok().map(|c| c.id()))
                .map(|oid| oid.to_string());

            local_branches.push(name.clone());
            local_branch_items.push(BranchItem {
                name,
                is_current,
                is_remote: false,
                target_commit_sha,
            });
        }
    }

    // 2. 遍历远程分支
    if let Ok(branches) = repo.branches(Some(BranchType::Remote)) {
        for (branch, _) in branches.flatten() {
            let name = branch
                .name()
                .ok()
                .flatten()
                .unwrap_or("unknown")
                .to_string();

            remote_branches.push(name);
        }
    }

    Ok(BranchList {
        current_branch: current_branch_name,
        local_branches,
        remote_branches,
        local_branch_items,
    })
}
