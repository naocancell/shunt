use std::fs;
use std::path::Path;
use git2::build::CheckoutBuilder;
use git2::{IndexAddOption, ObjectType, Repository, Signature};

use crate::git::error::{GitError, GitErrorCode};
use crate::git::status_tracker::get_status;
use crate::git::types::{CommitGraphConnection, CommitNode, GitCommitRef, RepoStatus};

/// 暂存一个或多个文件
pub fn stage_files(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let workdir = repo.workdir().ok_or_else(|| {
        GitError::new(GitErrorCode::InvalidGitRepo, "仓库缺少工作区目录")
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    for p_str in paths {
        let clean_str = p_str.trim().replace('\\', "/");
        if clean_str.is_empty() {
            continue;
        }

        let rel_path = Path::new(&clean_str);
        let full_path = workdir.join(rel_path);

        if full_path.exists() {
            index.add_path(rel_path).map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("暂存文件失败: {}", clean_str),
                    e.message().to_string(),
                )
            })?;
        } else {
            // 工作区文件已物理删除，从暂存区同步移除以标记为已删除
            let _ = index.remove_path(rel_path);
        }
    }

    index.write().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "写入暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    get_status(repo_path)
}

/// 暂存所有工作区修改与未跟踪新文件
pub fn stage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    // 添加修改与未跟踪文件
    index
        .add_all(["*"].iter(), IndexAddOption::DEFAULT, None)
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "批量添加文件至暂存区失败",
                e.message().to_string(),
            )
        })?;

    // 同步工作区已删除的文件状态
    index.update_all(["*"].iter(), None).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "批量同步删除状态至暂存区失败",
            e.message().to_string(),
        )
    })?;

    index.write().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "写入暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    get_status(repo_path)
}

/// 撤销暂存一个或多个文件
pub fn unstage_files(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok());

    if let Some(head) = head_commit {
        // 常规状态：以 HEAD 提交为参照恢复暂存区对应条目
        let clean_paths: Vec<String> = paths
            .iter()
            .map(|p| p.trim().replace('\\', "/"))
            .filter(|p| !p.is_empty())
            .collect();

        repo.reset_default(Some(&head), clean_paths.iter())
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "撤销暂存区文件失败",
                    e.message().to_string(),
                )
            })?;
    } else {
        // 边界状态：仓库初次提交前（尚无 HEAD），直接从 index 中移除该文件条目
        let mut index = repo.index().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "获取暂存区索引失败",
                e.message().to_string(),
            )
        })?;

        for p_str in paths {
            let clean_str = p_str.trim().replace('\\', "/");
            let _ = index.remove_path(Path::new(&clean_str));
        }

        index.write().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "写入暂存区索引失败",
                e.message().to_string(),
            )
        })?;
    }

    get_status(repo_path)
}

/// 撤销所有已暂存的内容
pub fn unstage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok());

    if let Some(head) = head_commit {
        repo.reset(&head, git2::ResetType::Mixed, None)
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "全部撤销暂存失败",
                    e.message().to_string(),
                )
            })?;
    } else {
        let mut index = repo.index().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "获取暂存区索引失败",
                e.message().to_string(),
            )
        })?;
        index.clear().map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "清空暂存区失败",
                e.message().to_string(),
            )
        })?;
        index.write().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "写入暂存区索引失败",
                e.message().to_string(),
            )
        })?;
    }

    get_status(repo_path)
}

/// 丢弃工作区变动（恢复修改或删除未跟踪新文件）
pub fn discard_changes(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let workdir = repo.workdir().ok_or_else(|| {
        GitError::new(GitErrorCode::InvalidGitRepo, "仓库缺少工作区目录")
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    for p_str in paths {
        let clean_str = p_str.trim().replace('\\', "/");
        if clean_str.is_empty() {
            continue;
        }

        // 防路径穿越安全性校验
        let rel_path = Path::new(&clean_str);
        if rel_path.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(GitError::new(
                GitErrorCode::InvalidGitRepo,
                format!("非法的文件相对路径: {}", clean_str),
            ));
        }

        let full_path = workdir.join(rel_path);

        // 检查文件是否在 index 中已跟踪
        if index.get_path(rel_path, 0).is_some() {
            // 已跟踪文件：用 index 中的状态覆盖工作区
            let mut checkout_opts = CheckoutBuilder::new();
            checkout_opts.force().path(rel_path);
            repo.checkout_index(Some(&mut index), Some(&mut checkout_opts))
                .map_err(|e| {
                    GitError::with_details(
                        GitErrorCode::Git2Error,
                        format!("还原工作区修改失败: {}", clean_str),
                        e.message().to_string(),
                    )
                })?;
        } else if full_path.exists() {
            // 未跟踪文件：物理删除
            if full_path.is_dir() {
                fs::remove_dir_all(&full_path).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        GitError::new(GitErrorCode::FileLocked, format!("目录被占用锁定: {}", clean_str))
                    } else {
                        GitError::from(e)
                    }
                })?;
            } else {
                fs::remove_file(&full_path).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        GitError::new(GitErrorCode::FileLocked, format!("文件被占用锁定: {}", clean_str))
                    } else {
                        GitError::from(e)
                    }
                })?;
            }
        }
    }

    get_status(repo_path)
}

/// 执行原子提交
pub fn commit(
    repo_path: &str,
    message: &str,
    author_name: Option<&str>,
    author_email: Option<&str>,
) -> Result<CommitNode, GitError> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err(GitError::new(
            GitErrorCode::EmptyCommitMessage,
            "提交说明不能为空",
        ));
    }

    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    let tree_oid = index.write_tree().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "生成 Git 树对象失败",
            e.message().to_string(),
        )
    })?;

    let tree = repo.find_tree(tree_oid).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "查找 Git 树对象失败",
            e.message().to_string(),
        )
    })?;

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok())
        .and_then(|obj| obj.into_commit().ok());

    // 检查是否有合并中的父节点 (MERGE_HEAD)
    let merge_head_oid = repo
        .find_reference("MERGE_HEAD")
        .ok()
        .and_then(|r| r.target());

    // 空提交防护：当首个提交暂存区为空，或非合并状态且树与 HEAD 树完全相同时拦截
    let is_empty_staged = (head_commit.is_none() && index.is_empty())
        || (merge_head_oid.is_none() && head_commit.as_ref().map(|p| p.tree_id()) == Some(tree_oid));
    if is_empty_staged {
        return Err(GitError::new(
            GitErrorCode::EmptyIndex,
            "Cannot create an empty commit without staged changes",
        ));
    }

    // 解析签名作者与邮箱
    let config = repo.config().ok();
    let final_name = author_name
        .map(|s| s.to_string())
        .or_else(|| config.as_ref().and_then(|c| c.get_string("user.name").ok()))
        .unwrap_or_else(|| "MyGit User".to_string());

    let final_email = author_email
        .map(|s| s.to_string())
        .or_else(|| config.as_ref().and_then(|c| c.get_string("user.email").ok()))
        .unwrap_or_else(|| "user@mygit.local".to_string());

    let signature = Signature::now(&final_name, &final_email).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "生成 Git 提交签名失败",
            e.message().to_string(),
        )
    })?;

    // 收集全部父提交
    let mut parents = Vec::new();
    if let Some(ref parent) = head_commit {
        parents.push(parent);
    }

    let merge_commit_obj = if let Some(m_oid) = merge_head_oid {
        repo.find_commit(m_oid).ok()
    } else {
        None
    };

    if let Some(ref m_commit) = merge_commit_obj {
        parents.push(m_commit);
    }

    let commit_oid = repo
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            msg,
            &tree,
            &parents,
        )
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "写入 Commit 失败",
                e.message().to_string(),
            )
        })?;

    // 若此前处于 Merge 状态，清理合并临时文件
    if repo.state() == git2::RepositoryState::Merge {
        let _ = repo.cleanup_state();
    }

    let parent_shas: Vec<String> = parents.iter().map(|p| p.id().to_string()).collect();
    let connections: Vec<CommitGraphConnection> = parent_shas
        .iter()
        .map(|p_sha| CommitGraphConnection {
            parent_sha: p_sha.clone(),
            from_lane: 0,
            to_lane: 0,
        })
        .collect();

    let sha_str = commit_oid.to_string();
    let short_sha = sha_str.chars().take(7).collect();
    let summary = msg.lines().next().unwrap_or("").to_string();

    Ok(CommitNode {
        sha: sha_str,
        short_sha,
        summary,
        message: msg.to_string(),
        author_name: final_name,
        author_email: final_email,
        timestamp: signature.when().seconds(),
        parent_shas,
        lane: 0,
        connections,
        refs: vec![GitCommitRef {
            name: "HEAD".to_string(),
            is_head: true,
            is_remote: false,
            is_tag: false,
        }],
    })
}
