use crate::git::conflict;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{ConflictFileContent, ConflictStrategy, RepoStatus};

/// 读取指定冲突文件的四路版本内容（Base/Ours/Theirs/工作区合并标记）
pub async fn get_conflict_content(
    repo_path: String,
    file_path: String,
) -> Result<ConflictFileContent, GitError> {
    tokio::task::spawn_blocking(move || {
        conflict::get_conflict_content(&repo_path, &file_path)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 按策略解决指定冲突文件并自动暂存标记为已解决
pub async fn resolve_conflict(
    repo_path: String,
    file_path: String,
    strategy: ConflictStrategy,
    custom_content: Option<String>,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || {
        conflict::resolve_conflict(&repo_path, &file_path, strategy, custom_content.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 中止进行中的 Merge / Rebase / Cherry-pick / Revert 操作
pub async fn abort_operation(repo_path: String) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || conflict::abort_operation(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
