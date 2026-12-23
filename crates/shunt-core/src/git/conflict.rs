//! 合并冲突四路内容解析、策略解决与中断恢复模块

use std::fs;
use std::path::Path;
use git2::{Oid, Repository, RepositoryState};

use crate::git::cli_fallback::run_git_cli;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::path_utils::resolve_safe_workdir_path;
use crate::git::status_tracker::get_status_with_repo;
use crate::git::types::{ConflictFileContent, ConflictStrategy, RepoStatus};

/// 读取指定 OID 的 Blob 原始字节并判断是否二进制
fn read_blob_bytes(repo: &Repository, oid: Oid) -> Option<(Vec<u8>, bool)> {
    let blob = repo.find_blob(oid).ok()?;
    let bytes = blob.content().to_vec();
    let check_len = bytes.len().min(8000);
    let is_bin = bytes[..check_len].contains(&0);
    Some((bytes, is_bin))
}

/// 从带 Git 冲突标记（<<<<<<< / ======= / >>>>>>>）的文本中解析「同时保留双方改动」的文本
fn resolve_markers_keep_both(merged_text: &str) -> Option<String> {
    let mut has_marker = false;
    let mut out_lines: Vec<&str> = Vec::new();
    let mut in_base_section = false;

    for line in merged_text.lines() {
        if line.starts_with("<<<<<<<") {
            has_marker = true;
            in_base_section = false;
            continue;
        }
        if line.starts_with("|||||||") {
            has_marker = true;
            in_base_section = true;
            continue;
        }
        if line.starts_with("=======") {
            has_marker = true;
            in_base_section = false;
            continue;
        }
        if line.starts_with(">>>>>>>") {
            has_marker = true;
            in_base_section = false;
            continue;
        }
        if !in_base_section {
            out_lines.push(line);
        }
    }

    if !has_marker {
        return None;
    }

    let mut result = out_lines.join("\n");
    if merged_text.ends_with('\n') {
        result.push('\n');
    }
    Some(result)
}

/// 读取指定冲突文件的四路版本内容（Base/Ours/Theirs/工作区 Merged）
pub fn get_conflict_content(
    repo_path: &str,
    file_path: &str,
) -> Result<ConflictFileContent, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let workdir = repo
        .workdir()
        .ok_or_else(|| GitError::new(GitErrorCode::InvalidGitRepo, "仓库缺少工作区目录"))?;
    let (clean_rel, full_path) = resolve_safe_workdir_path(workdir, file_path)?;

    let index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    // 在 index 冲突表中定位该文件的 stage 1 (ancestor) / stage 2 (ours) / stage 3 (theirs)
    let mut base_oid = None;
    let mut ours_oid = None;
    let mut theirs_oid = None;

    if let Ok(conflicts) = index.conflicts() {
        for conflict in conflicts.flatten() {
            let entry_path = conflict
                .our
                .as_ref()
                .or(conflict.their.as_ref())
                .or(conflict.ancestor.as_ref())
                .map(|e| String::from_utf8_lossy(&e.path).replace('\\', "/"));

            if entry_path.as_deref() == Some(clean_rel.as_str()) {
                base_oid = conflict.ancestor.map(|e| e.id);
                ours_oid = conflict.our.map(|e| e.id);
                theirs_oid = conflict.their.map(|e| e.id);
                break;
            }
        }
    }

    let mut is_binary = false;

    let base = base_oid.and_then(|oid| {
        let (bytes, bin) = read_blob_bytes(&repo, oid)?;
        if bin {
            is_binary = true;
            None
        } else {
            Some(String::from_utf8_lossy(&bytes).to_string())
        }
    });

    let ours = ours_oid.and_then(|oid| {
        let (bytes, bin) = read_blob_bytes(&repo, oid)?;
        if bin {
            is_binary = true;
            None
        } else {
            Some(String::from_utf8_lossy(&bytes).to_string())
        }
    });

    let theirs = theirs_oid.and_then(|oid| {
        let (bytes, bin) = read_blob_bytes(&repo, oid)?;
        if bin {
            is_binary = true;
            None
        } else {
            Some(String::from_utf8_lossy(&bytes).to_string())
        }
    });

    let merged = if full_path.exists() {
        let bytes = fs::read(&full_path).map_err(GitError::from)?;
        let check_len = bytes.len().min(8000);
        if bytes[..check_len].contains(&0) {
            is_binary = true;
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).to_string()
        }
    } else {
        String::new()
    };

    if is_binary {
        return Ok(ConflictFileContent {
            path: clean_rel,
            base: None,
            ours: None,
            theirs: None,
            merged: String::new(),
            is_binary: true,
        });
    }

    Ok(ConflictFileContent {
        path: clean_rel,
        base,
        ours,
        theirs,
        merged,
        is_binary: false,
    })
}

/// 按策略解决单个冲突文件并自动暂存标记为已解决
pub fn resolve_conflict(
    repo_path: &str,
    file_path: &str,
    strategy: ConflictStrategy,
    custom_content: Option<&str>,
) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let workdir = repo
        .workdir()
        .ok_or_else(|| GitError::new(GitErrorCode::InvalidGitRepo, "仓库缺少工作区目录"))?;
    let (clean_rel, full_path) = resolve_safe_workdir_path(workdir, file_path)?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    // 提取冲突对应的 ours/theirs 原始字节（同时支持二进制文件选择 ours/theirs）
    let mut ours_oid = None;
    let mut theirs_oid = None;
    if let Ok(conflicts) = index.conflicts() {
        for conflict in conflicts.flatten() {
            let entry_path = conflict
                .our
                .as_ref()
                .or(conflict.their.as_ref())
                .or(conflict.ancestor.as_ref())
                .map(|e| String::from_utf8_lossy(&e.path).replace('\\', "/"));
            if entry_path.as_deref() == Some(clean_rel.as_str()) {
                ours_oid = conflict.our.map(|e| e.id);
                theirs_oid = conflict.their.map(|e| e.id);
                break;
            }
        }
    }

    let resolved_bytes: Option<Vec<u8>> = match strategy {
        ConflictStrategy::Ours => ours_oid.and_then(|oid| repo.find_blob(oid).ok().map(|b| b.content().to_vec())),
        ConflictStrategy::Theirs => theirs_oid.and_then(|oid| repo.find_blob(oid).ok().map(|b| b.content().to_vec())),
        ConflictStrategy::Both => {
            // 优先剥离工作区冲突标记以精准保留双方改动，若无标记则拼接 ours + theirs
            let workdir_text = fs::read_to_string(&full_path).ok();
            if let Some(ref txt) = workdir_text {
                if let Some(combined) = resolve_markers_keep_both(txt) {
                    Some(combined.into_bytes())
                } else {
                    Some(txt.as_bytes().to_vec())
                }
            } else {
                let mut combined = Vec::new();
                if let Some(oid) = ours_oid {
                    if let Ok(blob) = repo.find_blob(oid) {
                        combined.extend_from_slice(blob.content());
                    }
                }
                if !combined.is_empty() && !combined.ends_with(b"\n") {
                    combined.push(b'\n');
                }
                if let Some(oid) = theirs_oid {
                    if let Ok(blob) = repo.find_blob(oid) {
                        combined.extend_from_slice(blob.content());
                    }
                }
                Some(combined)
            }
        }
        ConflictStrategy::Custom => {
            let content = custom_content.ok_or_else(|| {
                GitError::new(
                    GitErrorCode::InvalidPath,
                    "CUSTOM 解决策略必须提供 custom_content 内容",
                )
            })?;
            Some(content.as_bytes().to_vec())
        }
    };

    let rel_path = Path::new(&clean_rel);
    match resolved_bytes {
        Some(bytes) => {
            if let Some(parent) = full_path.parent() {
                fs::create_dir_all(parent).map_err(GitError::from)?;
            }
            fs::write(&full_path, &bytes).map_err(GitError::from)?;
            index.add_path(rel_path).map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("标记冲突已解决失败: {}", clean_rel),
                    e.message().to_string(),
                )
            })?;
        }
        None => {
            // 删除/修改冲突场景下所选一方删除了文件：移除工作区文件并清理冲突条目
            if full_path.exists() {
                let _ = fs::remove_file(&full_path);
            }
            let _ = index.remove_all([rel_path].iter(), None);
            let _ = index.remove_path(rel_path);
        }
    }

    index.write().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "写入暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    get_status_with_repo(&repo)
}

/// 中止当前进行中的 Merge / Rebase / Cherry-pick / Revert 操作并恢复干净工作区状态
pub fn abort_operation(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let state = repo.state();
    drop(repo);

    match state {
        RepositoryState::Merge => {
            run_git_cli(repo_path, &["merge", "--abort"])?;
        }
        RepositoryState::Rebase
        | RepositoryState::RebaseInteractive
        | RepositoryState::RebaseMerge => {
            run_git_cli(repo_path, &["rebase", "--abort"])?;
        }
        RepositoryState::CherryPick | RepositoryState::CherryPickSequence => {
            run_git_cli(repo_path, &["cherry-pick", "--abort"])?;
        }
        RepositoryState::Revert | RepositoryState::RevertSequence => {
            run_git_cli(repo_path, &["revert", "--abort"])?;
        }
        _ => {
            return Err(GitError::new(
                GitErrorCode::OperationInProgress,
                "当前仓库没有正在进行的 Merge/Rebase/Cherry-pick/Revert 操作可中止",
            ));
        }
    }

    let fresh_repo = Repository::open(repo_path).map_err(GitError::from)?;
    get_status_with_repo(&fresh_repo)
}
