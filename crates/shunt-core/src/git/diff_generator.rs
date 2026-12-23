use std::io::Read;
use git2::{Diff, DiffFlags, DiffOptions, Oid, Patch, Repository};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::path_utils::{resolve_safe_workdir_path, validate_relative_path};
use crate::git::types::{DiffHunk, DiffLine, DiffLineType, FileDiff};

/// 大 Diff 截断保护阈值：默认最多返回 5000 行或 1MB 文本，避免大文件卡死 WebView
pub const MAX_DIFF_LINES: usize = 5000;
pub const MAX_DIFF_BYTES: usize = 1024 * 1024;

/// 探测单个 Git Blob 是否包含 null 字节（Git 二进制标准判定）
fn blob_contains_null(repo: &Repository, oid: Oid) -> bool {
    if oid.is_zero() {
        return false;
    }
    if let Ok(blob) = repo.find_blob(oid) {
        let content = blob.content();
        let check_len = content.len().min(8000);
        return content[..check_len].contains(&0);
    }
    false
}

/// 检查文件是否属于二进制格式（支持 DiffFlags::NOT_BINARY 快速短路，消除冗余磁盘/ODB 读取）
/// - `staged_mode`:
///   - `Some(false)`：工作区 vs 暂存区，优先判 flags，未定再测工作区文件与 index blob
///   - `Some(true)`：暂存区 vs HEAD，绝不读工作区文件，只测 index 与 HEAD blob
///   - `None`：历史提交 Tree vs Tree，只测 delta 的 old/new blob
fn check_is_binary(
    repo: &Repository,
    path: &str,
    staged_mode: Option<bool>,
    delta_flags: DiffFlags,
    old_oid: Oid,
    new_oid: Oid,
) -> bool {
    if delta_flags.contains(DiffFlags::BINARY) {
        return true;
    }
    // libgit2 已明确判定为文本时直接短路，避免多余磁盘与 ODB 读取
    if delta_flags.contains(DiffFlags::NOT_BINARY) {
        return false;
    }

    if blob_contains_null(repo, old_oid) || blob_contains_null(repo, new_oid) {
        return true;
    }

    match staged_mode {
        Some(false) => {
            // 工作区差异场景：检测工作区物理文件前 8000 字节
            if let Some(workdir) = repo.workdir() {
                if let Ok((_, full_path)) = resolve_safe_workdir_path(workdir, path) {
                    if let Ok(file) = std::fs::File::open(&full_path) {
                        let mut buffer = [0u8; 8000];
                        if matches!((&file).take(8000).read(&mut buffer), Ok(n) if buffer[..n].contains(&0))
                        {
                            return true;
                        }
                    }
                }
            }
            if let Ok(idx) = repo.index() {
                if let Some(entry) = idx.get_path(std::path::Path::new(path), 0) {
                    if blob_contains_null(repo, entry.id) {
                        return true;
                    }
                }
            }
        }
        Some(true) => {
            // 暂存区差异场景：仅检测 index 与 HEAD 历史 blob，不读工作区
            if let Ok(idx) = repo.index() {
                if let Some(entry) = idx.get_path(std::path::Path::new(path), 0) {
                    if blob_contains_null(repo, entry.id) {
                        return true;
                    }
                }
            }
            if let Ok(head) = repo.head() {
                if let Ok(head_tree) = head.peel_to_tree() {
                    if let Ok(entry) = head_tree.get_path(std::path::Path::new(path)) {
                        if blob_contains_null(repo, entry.id()) {
                            return true;
                        }
                    }
                }
            }
        }
        None => {
            // 历史提交 Diff：old_oid 与 new_oid 已在上方完成检测
        }
    }

    false
}

/// 从已计算好的单文件 git2::Diff 中提取结构化 FileDiff（统一封装二进制判断与大文件截断保护）
fn extract_file_diff(
    repo: &Repository,
    diff: &Diff<'_>,
    norm_path: String,
    staged_mode: Option<bool>,
    force_full: bool,
) -> Result<FileDiff, GitError> {
    if diff.deltas().len() == 0 {
        return Ok(FileDiff {
            file_path: norm_path,
            old_file_path: None,
            is_binary: false,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
            is_truncated: false,
            total_lines: 0,
        });
    }

    let delta = diff.deltas().next().unwrap();
    let is_binary = check_is_binary(
        repo,
        &norm_path,
        staged_mode,
        delta.flags(),
        delta.old_file().id(),
        delta.new_file().id(),
    );
    let old_file_path = delta
        .old_file()
        .path()
        .map(|p| p.to_string_lossy().replace('\\', "/"));

    if is_binary {
        return Ok(FileDiff {
            file_path: norm_path,
            old_file_path,
            is_binary: true,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
            is_truncated: false,
            total_lines: 0,
        });
    }

    let patch = match Patch::from_diff(diff, 0) {
        Ok(Some(p)) => p,
        Ok(None) => {
            let preserved_is_binary = is_binary || delta.flags().contains(DiffFlags::BINARY);
            return Ok(FileDiff {
                file_path: norm_path,
                old_file_path,
                is_binary: preserved_is_binary,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
                is_truncated: false,
                total_lines: 0,
            });
        }
        Err(_) => {
            return Ok(FileDiff {
                file_path: norm_path,
                old_file_path,
                is_binary: true,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
                is_truncated: false,
                total_lines: 0,
            });
        }
    };

    let mut hunks = Vec::new();
    let mut total_additions = 0usize;
    let mut total_deletions = 0usize;
    let mut total_lines = 0usize;
    let mut emitted_lines = 0usize;
    let mut emitted_bytes = 0usize;
    let mut is_truncated = false;

    for hunk_idx in 0..patch.num_hunks() {
        let (hunk, line_count) = patch.hunk(hunk_idx).map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "解析 Diff Hunk 标头失败",
                e.message().to_string(),
            )
        })?;

        let header = String::from_utf8_lossy(hunk.header())
            .trim_end()
            .to_string();

        let mut lines = Vec::new();

        for line_idx in 0..line_count {
            let line = patch.line_in_hunk(hunk_idx, line_idx).map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "解析 Diff 行失败",
                    e.message().to_string(),
                )
            })?;

            total_lines += 1;
            let origin = line.origin();
            let line_type = match origin {
                '+' => {
                    total_additions += 1;
                    DiffLineType::Addition
                }
                '-' => {
                    total_deletions += 1;
                    DiffLineType::Deletion
                }
                _ => DiffLineType::Context,
            };

            if is_truncated {
                continue;
            }

            let raw_bytes = line.content();
            if !force_full
                && (emitted_lines >= MAX_DIFF_LINES
                    || emitted_bytes.saturating_add(raw_bytes.len()) > MAX_DIFF_BYTES)
            {
                is_truncated = true;
                continue;
            }

            let content = String::from_utf8_lossy(raw_bytes).to_string();
            emitted_lines += 1;
            emitted_bytes = emitted_bytes.saturating_add(content.len());

            lines.push(DiffLine {
                line_type,
                old_lineno: line.old_lineno(),
                new_lineno: line.new_lineno(),
                content,
            });
        }

        if !lines.is_empty() {
            hunks.push(DiffHunk {
                header,
                old_start: hunk.old_start(),
                old_lines: hunk.old_lines(),
                new_start: hunk.new_start(),
                new_lines: hunk.new_lines(),
                lines,
            });
        }
    }

    Ok(FileDiff {
        file_path: norm_path,
        old_file_path,
        is_binary: false,
        additions: total_additions,
        deletions: total_deletions,
        hunks,
        is_truncated,
        total_lines,
    })
}

/// 获取指定工作区/暂存区文件的 Unified Diff 结构（兼容原有 3 参数签名）
pub fn get_file_diff(
    repo_path: &str,
    file_path: &str,
    staged: bool,
) -> Result<FileDiff, GitError> {
    get_file_diff_with_options(repo_path, file_path, staged, false, false)
}

/// 获取指定文件的 Unified Diff 结构（支持空白忽略、大文件完整加载及通配符特殊路径保护）
pub fn get_file_diff_with_options(
    repo_path: &str,
    file_path: &str,
    staged: bool,
    ignore_whitespace: bool,
    force_full: bool,
) -> Result<FileDiff, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    if file_path.trim().is_empty() {
        return Ok(FileDiff {
            file_path: String::new(),
            old_file_path: None,
            is_binary: false,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
            is_truncated: false,
            total_lines: 0,
        });
    }

    let norm_path = validate_relative_path(file_path)?;
    let index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    let mut diff_opts = DiffOptions::new();
    diff_opts
        .pathspec(&norm_path)
        // 禁用 pathspec glob 通配，确保 pages/[id].tsx 等特殊路径精确匹配
        .disable_pathspec_match(true)
        .context_lines(3);

    if ignore_whitespace {
        diff_opts.ignore_whitespace(true).ignore_whitespace_eol(true);
    }

    let diff = if staged {
        let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        repo.diff_tree_to_index(head_tree.as_ref(), Some(&index), Some(&mut diff_opts))
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("生成暂存区 Diff 失败: {}", norm_path),
                    e.message().to_string(),
                )
            })?
    } else {
        // 开启 show_untracked_content(true) 确保未跟踪新文本文件也能输出完整新增 Hunk
        diff_opts
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .show_untracked_content(true);
        repo.diff_index_to_workdir(Some(&index), Some(&mut diff_opts))
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("生成工作区 Diff 失败: {}", norm_path),
                    e.message().to_string(),
                )
            })?
    };

    extract_file_diff(&repo, &diff, norm_path, Some(staged), force_full)
}

/// 获取指定历史提交中单个文件的 Unified Diff（支持多父提交切换、空白忽略与截断保护）
pub fn get_commit_file_diff(
    repo_path: &str,
    commit_id: &str,
    file_path: &str,
    parent_index: Option<usize>,
    ignore_whitespace: bool,
    force_full: bool,
) -> Result<FileDiff, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let norm_path = validate_relative_path(file_path)?;

    let obj = repo.revparse_single(commit_id).map_err(|e| {
        GitError::with_details(
            GitErrorCode::CommitNotFound,
            format!("未找到指定的提交: {}", commit_id),
            e.message().to_string(),
        )
    })?;

    let commit = obj.peel_to_commit().map_err(|_| {
        GitError::new(GitErrorCode::CommitNotFound, "目标对象不是 Commit 类型")
    })?;

    let commit_tree = commit.tree().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "获取 Commit 树对象失败",
            e.message().to_string(),
        )
    })?;

    let p_idx = parent_index.unwrap_or(0);
    let parent_tree = commit
        .parents()
        .nth(p_idx)
        .or_else(|| commit.parents().next())
        .and_then(|p| p.tree().ok());

    let mut diff_opts = DiffOptions::new();
    diff_opts
        .pathspec(&norm_path)
        .disable_pathspec_match(true)
        .context_lines(3);

    if ignore_whitespace {
        diff_opts.ignore_whitespace(true).ignore_whitespace_eol(true);
    }

    let mut diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), Some(&mut diff_opts))
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                format!("计算历史提交文件 Diff 失败: {}", norm_path),
                e.message().to_string(),
            )
        })?;

    // 如果在目标路径上没直接命中（例如该文件为重命名后的新路径），做一次全树 diff 兜底查找 rename 对应条目
    if diff.deltas().len() == 0 {
        let mut full_opts = DiffOptions::new();
        full_opts.context_lines(3);
        if ignore_whitespace {
            full_opts.ignore_whitespace(true).ignore_whitespace_eol(true);
        }
        if let Ok(mut full_diff) =
            repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), Some(&mut full_opts))
        {
            let _ = full_diff.find_similar(None);
            let matched_idx = full_diff.deltas().enumerate().find_map(|(i, d)| {
                let np = d
                    .new_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                let op = d
                    .old_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                if np.as_deref() == Some(norm_path.as_str())
                    || op.as_deref() == Some(norm_path.as_str())
                {
                    Some((i, op, np))
                } else {
                    None
                }
            });

            if let Some((_, Some(old_p), Some(new_p))) = matched_idx {
                let mut pair_opts = DiffOptions::new();
                pair_opts
                    .pathspec(&old_p)
                    .pathspec(&new_p)
                    .disable_pathspec_match(true)
                    .context_lines(3);
                if ignore_whitespace {
                    pair_opts.ignore_whitespace(true).ignore_whitespace_eol(true);
                }
                if let Ok(mut pair_diff) = repo.diff_tree_to_tree(
                    parent_tree.as_ref(),
                    Some(&commit_tree),
                    Some(&mut pair_opts),
                ) {
                    let _ = pair_diff.find_similar(None);
                    diff = pair_diff;
                }
            }
        }
    }

    extract_file_diff(&repo, &diff, norm_path, None, force_full)
}
