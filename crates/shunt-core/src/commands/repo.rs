use crate::git::error::{GitError, GitErrorCode};
use crate::git::repo_manager;
use crate::git::types::{BranchList, RepositoryInfo, RepoSignature};

/// 打开并读取仓库信息
pub async fn open_repository(
    repo_path: String,
) -> Result<RepositoryInfo, GitError> {
    tokio::task::spawn_blocking(move || repo_manager::open_repository(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 查询仓库的分支列表
pub async fn get_branches(
    repo_path: String,
) -> Result<BranchList, GitError> {
    tokio::task::spawn_blocking(move || repo_manager::get_branches(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 读取仓库配置的提交身份
pub async fn get_signature(
    repo_path: String,
) -> Result<RepoSignature, GitError> {
    tokio::task::spawn_blocking(move || repo_manager::get_signature(&repo_path))
        .await
        .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
