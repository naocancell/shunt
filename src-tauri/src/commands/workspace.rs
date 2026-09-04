use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::RepositoryInfo;

/// 扫描指定根目录下所有 Git 仓库（BFS，最多下钻 max_depth 层，默认 3）
#[command(rename_all = "snake_case")]
pub async fn scan_repositories(
    root_path: String,
    max_depth: Option<u8>,
) -> Result<Vec<RepositoryInfo>, GitError> {
    tauri::async_runtime::spawn_blocking(move || crate::git::workspace::scan_repositories(&root_path, max_depth))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
