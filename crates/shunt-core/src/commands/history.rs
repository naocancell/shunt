use crate::git::error::{GitError, GitErrorCode};
use crate::git::graph_builder::{self, CommitHistoryQuery};
use crate::git::types::{CommitDetail, CommitHistoryPage};

/// 分页查询提交历史及图谱拓扑数据（支持分支过滤、远端开关、后端关键词搜索与文件路径历史）
pub async fn get_commit_history(
    repo_path: String,
    limit: Option<usize>,
    offset: Option<usize>,
    branch: Option<String>,
    include_remotes: Option<bool>,
    search: Option<String>,
    file_path: Option<String>,
) -> Result<CommitHistoryPage, GitError> {
    let l = limit.unwrap_or(50);
    let o = offset.unwrap_or(0);
    let query = CommitHistoryQuery {
        branch,
        include_remotes: include_remotes.unwrap_or(true),
        search,
        file_path,
    };

    tokio::task::spawn_blocking(move || {
        graph_builder::get_commit_history_with_options(&repo_path, l, o, &query)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}

/// 查询单个提交的详情与文件改动统计（支持 merge commit 切换对比父提交）
pub async fn get_commit_details(
    repo_path: String,
    commit_id: String,
    parent_index: Option<usize>,
) -> Result<CommitDetail, GitError> {
    tokio::task::spawn_blocking(move || {
        graph_builder::get_commit_details_with_options(&repo_path, &commit_id, parent_index)
    })
    .await
    .map_err(|e| GitError::with_details(GitErrorCode::Unknown, "异步任务执行失败", e.to_string()))?
}
