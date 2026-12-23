use crate::git::diff_generator;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::FileDiff;

/// 获取指定工作区/暂存区文件的 Unified Diff（支持空白忽略与大文件完整加载）
pub async fn get_file_diff(
    repo_path: String,
    file_path: String,
    staged: bool,
    ignore_whitespace: Option<bool>,
    force_full: Option<bool>,
) -> Result<FileDiff, GitError> {
    let ignore_ws = ignore_whitespace.unwrap_or(false);
    let full = force_full.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        diff_generator::get_file_diff_with_options(&repo_path, &file_path, staged, ignore_ws, full)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 获取指定历史提交中单个文件的 Unified Diff
pub async fn get_commit_file_diff(
    repo_path: String,
    commit_id: String,
    file_path: String,
    parent_index: Option<usize>,
    ignore_whitespace: Option<bool>,
    force_full: Option<bool>,
) -> Result<FileDiff, GitError> {
    let ignore_ws = ignore_whitespace.unwrap_or(false);
    let full = force_full.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        diff_generator::get_commit_file_diff(
            &repo_path,
            &commit_id,
            &file_path,
            parent_index,
            ignore_ws,
            full,
        )
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
