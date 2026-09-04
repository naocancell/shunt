use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::staging_engine;
use crate::git::types::{CommitNode, RepoStatus};

/// 暂存一个或多个文件
#[command(rename_all = "snake_case")]
pub async fn stage_files(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || staging_engine::stage_files(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 暂存工作区所有修改与新文件
#[command(rename_all = "snake_case")]
pub async fn stage_all(
    repo_path: String,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || staging_engine::stage_all(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 撤销暂存一个或多个文件
#[command(rename_all = "snake_case")]
pub async fn unstage_files(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || staging_engine::unstage_files(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 撤销所有暂存区变动
#[command(rename_all = "snake_case")]
pub async fn unstage_all(
    repo_path: String,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || staging_engine::unstage_all(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 丢弃工作区指定文件的修改或删除未跟踪新文件
#[command(rename_all = "snake_case")]
pub async fn discard_changes(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || staging_engine::discard_changes(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 执行原子提交
#[command(rename_all = "snake_case")]
pub async fn commit(
    repo_path: String,
    message: String,
    author_name: Option<String>,
    author_email: Option<String>,
) -> Result<CommitNode, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        staging_engine::commit(
            &repo_path,
            &message,
            author_name.as_deref(),
            author_email.as_deref(),
        )
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
