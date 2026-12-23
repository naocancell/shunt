use crate::git::error::{GitError, GitErrorCode};
use crate::git::staging_engine;
use crate::git::types::{CommitNode, RepoStatus};

/// 暂存一个或多个文件（支持安全目录路径自动展开）
pub async fn stage_files(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || staging_engine::stage_files(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 暂存工作区所有修改与新文件
pub async fn stage_all(repo_path: String) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || staging_engine::stage_all(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 撤销暂存一个或多个文件（支持安全目录路径自动展开）
pub async fn unstage_files(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || staging_engine::unstage_files(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 撤销所有暂存区变动
pub async fn unstage_all(repo_path: String) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || staging_engine::unstage_all(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 丢弃工作区指定文件的修改或安全删除未跟踪新文件
pub async fn discard_changes(
    repo_path: String,
    paths: Vec<String>,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || staging_engine::discard_changes(&repo_path, &paths))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// Hunk 级精准暂存
pub async fn stage_hunk(
    repo_path: String,
    file_path: String,
    patch: String,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || {
        staging_engine::stage_hunk(&repo_path, &file_path, &patch)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// Hunk 级精准取消暂存
pub async fn unstage_hunk(
    repo_path: String,
    file_path: String,
    patch: String,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || {
        staging_engine::unstage_hunk(&repo_path, &file_path, &patch)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// Hunk 级精准丢弃工作区改动
pub async fn discard_hunk(
    repo_path: String,
    file_path: String,
    patch: String,
) -> Result<RepoStatus, GitError> {
    tokio::task::spawn_blocking(move || {
        staging_engine::discard_hunk(&repo_path, &file_path, &patch)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 执行原子提交（支持可选 amend 修正最近一次提交）
pub async fn commit(
    repo_path: String,
    message: String,
    author_name: Option<String>,
    author_email: Option<String>,
    amend: Option<bool>,
) -> Result<CommitNode, GitError> {
    let do_amend = amend.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        staging_engine::commit_with_options(
            &repo_path,
            &message,
            author_name.as_deref(),
            author_email.as_deref(),
            do_amend,
        )
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
