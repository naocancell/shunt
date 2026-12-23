use crate::git::error::{GitError, GitErrorCode};
use crate::git::remote_and_branch;
use crate::git::types::{CommitChangedFile, OperationResult, StashEntry};

/// 切换检出分支
pub async fn checkout_branch(
    repo_path: String,
    branch_name: String,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::checkout_branch(&repo_path, &branch_name)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 新建分支（支持基于任意提交或分支起点 start_point 创建）
pub async fn create_branch(
    repo_path: String,
    branch_name: String,
    checkout: Option<bool>,
    start_point: Option<String>,
) -> Result<String, GitError> {
    let do_checkout = checkout.unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        remote_and_branch::create_branch_with_options(
            &repo_path,
            &branch_name,
            do_checkout,
            start_point.as_deref(),
        )
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 重命名本地分支
pub async fn rename_branch(
    repo_path: String,
    old_name: String,
    new_name: String,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::rename_branch(&repo_path, &old_name, &new_name)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 合并指定分支到当前分支
pub async fn merge_branch(
    repo_path: String,
    branch_name: String,
    no_ff: Option<bool>,
) -> Result<OperationResult, GitError> {
    let is_no_ff = no_ff.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        remote_and_branch::merge_branch(&repo_path, &branch_name, is_no_ff)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 删除分支
pub async fn delete_branch(
    repo_path: String,
    branch_name: String,
    force: Option<bool>,
) -> Result<String, GitError> {
    let is_force = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        remote_and_branch::delete_branch(&repo_path, &branch_name, is_force)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取仓库关联的远程仓库名称列表
pub async fn get_remotes(repo_path: String) -> Result<Vec<String>, GitError> {
    tokio::task::spawn_blocking(move || remote_and_branch::get_remotes(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 推送到远端
pub async fn git_push(
    repo_path: String,
    remote: Option<String>,
    branch: Option<String>,
    force: Option<bool>,
) -> Result<String, GitError> {
    let is_force = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        remote_and_branch::push(&repo_path, remote.as_deref(), branch.as_deref(), is_force)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 从远端拉取
pub async fn git_pull(
    repo_path: String,
    remote: Option<String>,
    branch: Option<String>,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::pull(&repo_path, remote.as_deref(), branch.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 抓取远端更新
pub async fn git_fetch(
    repo_path: String,
    remote: Option<String>,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::fetch(&repo_path, remote.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 暂存到 Stash
pub async fn stash_save(
    repo_path: String,
    message: Option<String>,
    include_untracked: Option<bool>,
) -> Result<String, GitError> {
    let inc = include_untracked.unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        remote_and_branch::stash_save(&repo_path, message.as_deref(), inc)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 恢复/弹出 Stash
pub async fn stash_pop(
    repo_path: String,
    index: Option<usize>,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || remote_and_branch::stash_pop(&repo_path, index))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 应用指定 Stash（不删除条目）
pub async fn stash_apply(repo_path: String, index: usize) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || remote_and_branch::stash_apply(&repo_path, index))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 删除指定 Stash 条目
pub async fn stash_drop(repo_path: String, index: usize) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || remote_and_branch::stash_drop(&repo_path, index))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取原始 Stash 列表（兼容旧接口）
pub async fn stash_list(repo_path: String) -> Result<Vec<String>, GitError> {
    tokio::task::spawn_blocking(move || remote_and_branch::stash_list(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取结构化 Stash 储藏列表
pub async fn stash_list_detailed(repo_path: String) -> Result<Vec<StashEntry>, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::stash_list_detailed(&repo_path)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取指定 Stash 条目包含的变更文件列表
pub async fn stash_show_files(
    repo_path: String,
    index: usize,
) -> Result<Vec<CommitChangedFile>, GitError> {
    tokio::task::spawn_blocking(move || {
        remote_and_branch::stash_show_files(&repo_path, index)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
