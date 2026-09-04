use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::repo_manager;
use crate::git::types::{BranchList, RepositoryInfo};

/// 打开并读取仓库信息
#[command(rename_all = "snake_case")]
pub async fn open_repository(
    repo_path: String,
) -> Result<RepositoryInfo, GitError> {
    tauri::async_runtime::spawn_blocking(move || repo_manager::open_repository(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 查询仓库的分支列表
#[command(rename_all = "snake_case")]
pub async fn get_branches(
    repo_path: String,
) -> Result<BranchList, GitError> {
    tauri::async_runtime::spawn_blocking(move || repo_manager::get_branches(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
