use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::status_tracker;
use crate::git::types::RepoStatus;

/// 获取仓库工作区与暂存区变动状态
#[command(rename_all = "snake_case")]
pub async fn get_status(
    repo_path: String,
) -> Result<RepoStatus, GitError> {
    tauri::async_runtime::spawn_blocking(move || status_tracker::get_status(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

