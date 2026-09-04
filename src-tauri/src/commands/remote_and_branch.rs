use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::remote_and_branch;

/// 切换检出分支
#[command(rename_all = "snake_case")]
pub async fn checkout_branch(
    repo_path: String,
    branch_name: String,
) -> Result<String, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::checkout_branch(&repo_path, &branch_name)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 新建分支
#[command(rename_all = "snake_case")]
pub async fn create_branch(
    repo_path: String,
    branch_name: String,
    checkout: Option<bool>,
) -> Result<String, GitError> {
    let do_checkout = checkout.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::create_branch(&repo_path, &branch_name, do_checkout)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 删除分支
#[command(rename_all = "snake_case")]
pub async fn delete_branch(
    repo_path: String,
    branch_name: String,
    force: Option<bool>,
) -> Result<String, GitError> {
    let is_force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::delete_branch(&repo_path, &branch_name, is_force)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取仓库关联的远程仓库名称列表
#[command(rename_all = "snake_case")]
pub async fn get_remotes(
    repo_path: String,
) -> Result<Vec<String>, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::get_remotes(&repo_path)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 推送到远端
#[command(rename_all = "snake_case")]
pub async fn git_push(
    repo_path: String,
    remote: Option<String>,
    branch: Option<String>,
    force: Option<bool>,
) -> Result<String, GitError> {
    let is_force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::push(&repo_path, remote.as_deref(), branch.as_deref(), is_force)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 从远端拉取
#[command(rename_all = "snake_case")]
pub async fn git_pull(
    repo_path: String,
    remote: Option<String>,
    branch: Option<String>,
) -> Result<String, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::pull(&repo_path, remote.as_deref(), branch.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 抓取远端更新
#[command(rename_all = "snake_case")]
pub async fn git_fetch(
    repo_path: String,
    remote: Option<String>,
) -> Result<String, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::fetch(&repo_path, remote.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 暂存到 Stash
#[command(rename_all = "snake_case")]
pub async fn stash_save(
    repo_path: String,
    message: Option<String>,
    include_untracked: Option<bool>,
) -> Result<String, GitError> {
    let inc = include_untracked.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::stash_save(&repo_path, message.as_deref(), inc)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 恢复/弹出 Stash
#[command(rename_all = "snake_case")]
pub async fn stash_pop(
    repo_path: String,
    index: Option<usize>,
) -> Result<String, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::stash_pop(&repo_path, index)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取 Stash 列表
#[command(rename_all = "snake_case")]
pub async fn stash_list(
    repo_path: String,
) -> Result<Vec<String>, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_and_branch::stash_list(&repo_path)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
