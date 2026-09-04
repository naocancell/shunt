use tauri::command;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::graph_builder;
use crate::git::types::{CommitDetail, CommitHistoryPage};

/// 分页查询提交历史及图谱拓扑数据
#[command(rename_all = "snake_case")]
pub async fn get_commit_history(
    repo_path: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<CommitHistoryPage, GitError> {
    let l = limit.unwrap_or(50);
    let o = offset.unwrap_or(0);

    tauri::async_runtime::spawn_blocking(move || {
        graph_builder::get_commit_history(&repo_path, l, o)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 查询单个提交的详情与文件改动统计
#[command(rename_all = "snake_case")]
pub async fn get_commit_details(
    repo_path: String,
    commit_id: String,
) -> Result<CommitDetail, GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        graph_builder::get_commit_details(&repo_path, &commit_id)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
