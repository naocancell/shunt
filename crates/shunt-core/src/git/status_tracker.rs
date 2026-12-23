use git2::{Repository, Status, StatusOptions, StatusShow};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{FileDeltaStatus, FileStatusItem, RepoStatus};

/// 复用已打开的 Repository 实例扫描工作区与暂存区状态（避免重复 open 仓库）
pub fn get_status_with_repo(repo: &Repository) -> Result<RepoStatus, GitError> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        .show(StatusShow::IndexAndWorkdir)
        .renames_head_to_index(true)
        .renames_index_to_workdir(true);

    let statuses = repo.statuses(Some(&mut opts)).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "扫描仓库工作区状态失败",
            e.message().to_string(),
        )
    })?;

    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut conflicted = Vec::new();
    let mut has_conflicts = false;

    for entry in statuses.iter() {
        let status = entry.status();
        let path = entry.path().unwrap_or("").replace('\\', "/");
        if path.is_empty() {
            continue;
        }

        // 检查是否存在合并冲突：同时写入独立 conflicted 列表，并保留在 unstaged 中以兼容现有测试
        if status.contains(Status::CONFLICTED) {
            has_conflicts = true;
            let item = FileStatusItem {
                path: path.clone(),
                old_path: None,
                status: FileDeltaStatus::Conflicted,
                is_staged: false,
            };
            conflicted.push(item.clone());
            unstaged.push(item);
            continue;
        }

        // 1. 暂存区变动 (Index vs HEAD)
        if status.intersects(
            Status::INDEX_NEW
                | Status::INDEX_MODIFIED
                | Status::INDEX_DELETED
                | Status::INDEX_RENAMED
                | Status::INDEX_TYPECHANGE,
        ) {
            let (delta_status, old_path) = if status.contains(Status::INDEX_NEW) {
                (FileDeltaStatus::Added, None)
            } else if status.contains(Status::INDEX_DELETED) {
                (FileDeltaStatus::Deleted, None)
            } else if status.contains(Status::INDEX_RENAMED) {
                let old_p = entry
                    .head_to_index()
                    .and_then(|d| d.old_file().path())
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                (FileDeltaStatus::Renamed, old_p)
            } else {
                (FileDeltaStatus::Modified, None)
            };

            staged.push(FileStatusItem {
                path: path.clone(),
                old_path,
                status: delta_status,
                is_staged: true,
            });
        }

        // 2. 工作区已跟踪文件修改 (Workdir vs Index)
        if status.intersects(
            Status::WT_MODIFIED
                | Status::WT_DELETED
                | Status::WT_RENAMED
                | Status::WT_TYPECHANGE,
        ) {
            let (delta_status, old_path) = if status.contains(Status::WT_DELETED) {
                (FileDeltaStatus::Deleted, None)
            } else if status.contains(Status::WT_RENAMED) {
                let old_p = entry
                    .index_to_workdir()
                    .and_then(|d| d.old_file().path())
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                (FileDeltaStatus::Renamed, old_p)
            } else {
                (FileDeltaStatus::Modified, None)
            };

            unstaged.push(FileStatusItem {
                path: path.clone(),
                old_path,
                status: delta_status,
                is_staged: false,
            });
        }

        // 3. 工作区未跟踪新文件 (WT_NEW)
        if status.contains(Status::WT_NEW) {
            untracked.push(FileStatusItem {
                path: path.clone(),
                old_path: None,
                status: FileDeltaStatus::Untracked,
                is_staged: false,
            });
        }
    }

    let is_clean =
        staged.is_empty() && unstaged.is_empty() && untracked.is_empty() && conflicted.is_empty();

    Ok(RepoStatus {
        staged,
        unstaged,
        untracked,
        conflicted,
        is_clean,
        has_conflicts,
    })
}

/// 扫描指定仓库的工作区与暂存区，提取变更与冲突状态
pub fn get_status(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    get_status_with_repo(&repo)
}
