use std::collections::HashSet;
use std::path::Path;
use git2::{BranchType, Repository, RepositoryState};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{BranchItem, BranchList, RepoSignature, RepoState, RepositoryInfo};

/// 将 libgit2 的仓库状态映射为统一的 RepoState 契约枚举
pub fn map_repo_state(state: RepositoryState) -> RepoState {
    match state {
        RepositoryState::Merge => RepoState::Merge,
        RepositoryState::Rebase
        | RepositoryState::RebaseInteractive
        | RepositoryState::RebaseMerge => RepoState::Rebase,
        RepositoryState::CherryPick | RepositoryState::CherryPickSequence => RepoState::CherryPick,
        RepositoryState::Revert | RepositoryState::RevertSequence => RepoState::Revert,
        _ => RepoState::Clean,
    }
}

/// 读取仓库配置的提交身份（user.name / user.email，含全局配置），缺失时为 None
pub fn get_signature(repo_path: &str) -> Result<RepoSignature, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;
    let config = repo.config().map_err(GitError::from)?;
    Ok(RepoSignature {
        name: config.get_string("user.name").ok(),
        email: config.get_string("user.email").ok(),
    })
}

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
    let repo_state = map_repo_state(repo.state());

    let (current_branch, head_commit_sha) = match repo.head() {
        Ok(head_ref) => {
            let branch = if is_detached {
                None
            } else {
                head_ref.shorthand().map(|s| s.to_string())
            };
            let sha = head_ref
                .peel_to_commit()
                .ok()
                .map(|c| c.id())
                .or_else(|| head_ref.target())
                .map(|oid| oid.to_string());
            (branch, sha)
        }
        Err(_) => {
            // 空仓库或初始分支尚未有任何 Commit（Unborn HEAD）
            let branch = repo
                .find_reference("HEAD")
                .ok()
                .and_then(|r| {
                    r.symbolic_target()
                        .map(|s| s.strip_prefix("refs/heads/").unwrap_or(s).to_string())
                });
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
        repo_state,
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
                repo.find_reference("HEAD").ok().and_then(|r| {
                    r.symbolic_target()
                        .map(|s| s.strip_prefix("refs/heads/").unwrap_or(s).to_string())
                })
            })
    };

    let mut local_branches = Vec::new();
    let mut remote_branches = Vec::new();
    let mut remote_set = HashSet::new();
    let mut local_branch_items = Vec::new();

    // 1. 先遍历远程分支，使用 HashSet 加速上游匹配
    if let Ok(branches) = repo.branches(Some(BranchType::Remote)) {
        for (branch, _) in branches.flatten() {
            let name = branch
                .name()
                .ok()
                .flatten()
                .unwrap_or("unknown")
                .to_string();
            // 过滤掉 origin/HEAD 等符号指针展示噪点
            if name.ends_with("/HEAD") {
                continue;
            }
            remote_set.insert(name.clone());
            remote_branches.push(name);
        }
    }

    // 2. 遍历本地分支，并计算相对上游的超前/落后提交数
    if let Ok(branches) = repo.branches(Some(BranchType::Local)) {
        for (branch, _) in branches.flatten() {
            let name = branch
                .name()
                .ok()
                .flatten()
                .unwrap_or("unknown")
                .to_string();
            let is_current = current_branch_name.as_deref() == Some(&name);
            let local_oid = branch.get().peel_to_commit().ok().map(|c| c.id());
            let target_commit_sha = local_oid.map(|oid| oid.to_string());

            // 上游分支：优先取 git 配置的 upstream，否则 O(1) 猜测 origin/<name>
            let upstream: Option<String> = branch
                .upstream()
                .ok()
                .and_then(|u| u.name().ok().flatten().map(|s| s.to_string()))
                .or_else(|| {
                    let guess = format!("origin/{}", name);
                    remote_set.contains(&guess).then_some(guess)
                });

            // 超前/落后计数（任一环节失败则保守返回 0，避免阻塞分支列表）
            let (ahead, behind) = match (&upstream, local_oid) {
                (Some(up), Some(local)) => repo
                    .revparse_single(up)
                    .ok()
                    .and_then(|obj| obj.peel_to_commit().ok())
                    .and_then(|remote_commit| repo.graph_ahead_behind(local, remote_commit.id()).ok())
                    .unwrap_or((0, 0)),
                _ => (0, 0),
            };

            local_branches.push(name.clone());
            local_branch_items.push(BranchItem {
                name,
                is_current,
                is_remote: false,
                target_commit_sha,
                upstream,
                ahead,
                behind,
            });
        }
    }

    Ok(BranchList {
        current_branch: current_branch_name,
        local_branches,
        remote_branches,
        local_branch_items,
    })
}
