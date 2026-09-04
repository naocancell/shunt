use tauri::command;
use crate::git::diff_generator;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::FileDiff;

/// 获取指定文件的 Unified Diff
#[command(rename_all = "snake_case")]
pub async fn get_file_diff(
    repo_path: String,
    file_path: String,
    staged: bool,
) -> Result<FileDiff, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        diff_generator::get_file_diff(&repo_path, &file_path, staged)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
