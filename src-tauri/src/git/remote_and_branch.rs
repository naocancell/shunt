/**
 * 远程同步与分支高级管理模块
 * 封装分支切换、创建、删除，远程 Push、Pull、Fetch 以及 Stash 储藏操作
 * 基于系统原生 Git CLI，无缝复用本地 SSH 密钥与凭据管理器
 */

use crate::git::cli_fallback::run_git_cli;
use crate::git::error::{GitError, GitErrorCode};

/// 切换检出分支（支持本地分支与远程分支）
pub fn checkout_branch(repo_path: &str, branch: &str) -> Result<String, GitError> {
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(GitError::new(GitErrorCode::InvalidGitRepo, "分支名不能为空"));
    }

    // 若检出远程分支（如 origin/feat-1），如果本地已有 feat-1 则切换，否则基于远程创建本地分支
    if branch.starts_with("origin/") || branch.starts_with("upstream/") {
        let local_name = branch.split('/').skip(1).collect::<Vec<_>>().join("/");
        // 尝试直接通过 git checkout <local_name>
        match run_git_cli(repo_path, &["checkout", &local_name]) {
            Ok(out) => return Ok(out),
            Err(_) => {
                // 若失败，尝试使用 --track 检出
                return run_git_cli(repo_path, &["checkout", "--track", branch]);
            }
        }
    }

    run_git_cli(repo_path, &["checkout", branch])
}

/// 新建分支（支持选择是否直接检出）
pub fn create_branch(repo_path: &str, branch: &str, checkout: bool) -> Result<String, GitError> {
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(GitError::new(GitErrorCode::InvalidGitRepo, "分支名不能为空"));
    }

    if checkout {
        run_git_cli(repo_path, &["checkout", "-b", branch])
    } else {
        run_git_cli(repo_path, &["branch", branch])
    }
}

/// 删除分支（支持强制删除 -D）
pub fn delete_branch(repo_path: &str, branch: &str, force: bool) -> Result<String, GitError> {
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(GitError::new(GitErrorCode::InvalidGitRepo, "分支名不能为空"));
    }

    let flag = if force { "-D" } else { "-d" };
    run_git_cli(repo_path, &["branch", flag, branch])
}

/// 获取仓库关联的远程仓库名称列表（如 ["origin"]），无关联时返回空数组
pub fn get_remotes(repo_path: &str) -> Result<Vec<String>, GitError> {
    let repo = git2::Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;
    let remotes = repo.remotes().map_err(GitError::from)?;
    Ok(remotes
        .iter()
        .flatten()
        .map(|s| s.to_string())
        .collect())
}

/// 推送到远程仓库
pub fn push(
    repo_path: &str,
    remote: Option<&str>,
    branch: Option<&str>,
    force: bool,
) -> Result<String, GitError> {
    let mut args = vec!["push"];
    if force {
        args.push("--force-with-lease");
    }

    match (remote, branch) {
        (Some(r), Some(b)) if !r.is_empty() && !b.is_empty() => {
            args.push(r);
            args.push(b);
        }
        (Some(r), None) if !r.is_empty() => {
            args.push(r);
        }
        _ => {}
    }

    run_git_cli(repo_path, &args)
}

/// 从远程仓库拉取
pub fn pull(
    repo_path: &str,
    remote: Option<&str>,
    branch: Option<&str>,
) -> Result<String, GitError> {
    let mut args = vec!["pull"];
    match (remote, branch) {
        (Some(r), Some(b)) if !r.is_empty() && !b.is_empty() => {
            args.push(r);
            args.push(b);
        }
        (Some(r), None) if !r.is_empty() => {
            args.push(r);
        }
        _ => {}
    }

    run_git_cli(repo_path, &args)
}

/// 从远程抓取更新
pub fn fetch(repo_path: &str, remote: Option<&str>) -> Result<String, GitError> {
    let mut args = vec!["fetch", "--prune"];
    if let Some(r) = remote {
        if !r.is_empty() {
            args.push(r);
        }
    } else {
        args.push("--all");
    }

    run_git_cli(repo_path, &args)
}

/// 暂存工作区修改到 Stash 储藏区
pub fn stash_save(
    repo_path: &str,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<String, GitError> {
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    if let Some(msg) = message {
        if !msg.trim().is_empty() {
            args.push("-m");
            args.push(msg);
        }
    }

    run_git_cli(repo_path, &args)
}

/// 弹出并应用最近的 Stash 储藏
pub fn stash_pop(repo_path: &str, index: Option<usize>) -> Result<String, GitError> {
    let stash_ref = match index {
        Some(idx) => format!("stash@{{{}}}", idx),
        None => "stash@{0}".to_string(),
    };

    run_git_cli(repo_path, &["stash", "pop", &stash_ref])
}

/// 获取当前仓库的 Stash 储藏列表
pub fn stash_list(repo_path: &str) -> Result<Vec<String>, GitError> {
    let output = run_git_cli(repo_path, &["stash", "list"])?;
    let list = output
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_remotes_empty_then_added() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        let root = dir.path().to_string_lossy().to_string();

        assert!(get_remotes(&root).unwrap().is_empty());

        repo.remote("origin", "https://example.com/demo.git").unwrap();
        assert_eq!(get_remotes(&root).unwrap(), vec!["origin".to_string()]);
    }

    #[test]
    fn get_remotes_invalid_path_errors() {
        let err = get_remotes("C:/__definitely_not_exist_xyz__").unwrap_err();
        assert_eq!(err.code, GitErrorCode::InvalidGitRepo);
    }
}
