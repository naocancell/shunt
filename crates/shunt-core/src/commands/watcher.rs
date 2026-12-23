use crate::git::error::GitError;
use crate::git::watcher::{RepoChangedCallback, WatcherState};

/// 开启对指定仓库工作区与 `.git` 引用的后台监听（变更时触发传入回调）
pub async fn watch_repository(
    watcher_state: &WatcherState,
    on_change: RepoChangedCallback,
    repo_path: String,
) -> Result<(), GitError> {
    watcher_state.watch(on_change, repo_path)
}

/// 停止当前激活的仓库文件监听
pub async fn unwatch_repository(watcher_state: &WatcherState) -> Result<(), GitError> {
    watcher_state.unwatch();
    Ok(())
}
