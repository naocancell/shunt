use crate::git::error::{GitError, GitErrorCode};
use crate::git::operations;
use crate::git::types::{OperationResult, ResetMode, TagItem};

/// 游离检出指定提交
pub async fn checkout_commit(
    repo_path: String,
    commit_id: String,
) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || {
        operations::checkout_commit(&repo_path, &commit_id)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 拣选指定提交到当前分支（Cherry-pick）
pub async fn cherry_pick_commit(
    repo_path: String,
    commit_id: String,
) -> Result<OperationResult, GitError> {
    tokio::task::spawn_blocking(move || {
        operations::cherry_pick_commit(&repo_path, &commit_id)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 逆向撤销指定提交（Revert）
pub async fn revert_commit(
    repo_path: String,
    commit_id: String,
) -> Result<OperationResult, GitError> {
    tokio::task::spawn_blocking(move || operations::revert_commit(&repo_path, &commit_id))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 将当前分支重置到目标提交（Soft/Mixed/Hard）
pub async fn reset_to_commit(
    repo_path: String,
    commit_id: String,
    mode: ResetMode,
) -> Result<OperationResult, GitError> {
    tokio::task::spawn_blocking(move || {
        operations::reset_to_commit(&repo_path, &commit_id, mode)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 列出仓库中全部标签（轻量与附注）
pub async fn list_tags(repo_path: String) -> Result<Vec<TagItem>, GitError> {
    tokio::task::spawn_blocking(move || operations::list_tags(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 创建新标签（message 非空时自动创建附注标签）
pub async fn create_tag(
    repo_path: String,
    name: String,
    target_sha: Option<String>,
    message: Option<String>,
) -> Result<TagItem, GitError> {
    tokio::task::spawn_blocking(move || {
        operations::create_tag(&repo_path, &name, target_sha.as_deref(), message.as_deref())
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 删除本地标签
pub async fn delete_tag(repo_path: String, name: String) -> Result<String, GitError> {
    tokio::task::spawn_blocking(move || operations::delete_tag(&repo_path, &name))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
