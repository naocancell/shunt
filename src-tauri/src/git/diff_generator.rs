use std::io::Read;
use git2::{DiffFlags, DiffOptions, Patch, Repository};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{DiffHunk, DiffLine, DiffLineType, FileDiff};

/// 检查文件是否属于二进制格式（基于 flags 与前 8000 字节 null-byte 探测）
fn check_is_binary(repo: &Repository, path: &str, _staged: bool, delta_flags: DiffFlags) -> bool {
    if delta_flags.contains(DiffFlags::BINARY) {
        return true;
    }

    // 检查工作区文件是否存在且包含 null 字节（Git 规范判断方式）
    if let Some(workdir) = repo.workdir() {
        let full_path = workdir.join(path);
        if let Ok(file) = std::fs::File::open(&full_path) {
            let mut buffer = [0u8; 8000];
            if matches!((&file).take(8000).read(&mut buffer), Ok(n) if buffer[..n].contains(&0)) {
                return true;
            }
        }
    }

    // 检查索引（Index）中的 blob
    if let Ok(idx) = repo.index() {
        if let Some(entry) = idx.get_path(std::path::Path::new(path), 0) {
            if let Ok(blob) = repo.find_blob(entry.id) {
                let content = blob.content();
                let check_len = content.len().min(8000);
                if content[..check_len].contains(&0) {
                    return true;
                }
            }
        }
    }

    // 当文件从工作区或索引中被删除时，检查 HEAD 提交树中的历史 blob
    if let Ok(head) = repo.head() {
        if let Ok(head_tree) = head.peel_to_tree() {
            if let Ok(entry) = head_tree.get_path(std::path::Path::new(path)) {
                if let Ok(blob) = repo.find_blob(entry.id()) {
                    let content = blob.content();
                    let check_len = content.len().min(8000);
                    if content[..check_len].contains(&0) {
                        return true;
                    }
                }
            }
        }
    }

    false
}

/// 获取指定文件的 Unified Diff 结构
pub fn get_file_diff(
    repo_path: &str,
    file_path: &str,
    staged: bool,
) -> Result<FileDiff, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let norm_path = file_path.replace('\\', "/");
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
        .ignore_whitespace_eol(true)
        .context_lines(3);

    let diff = if staged {
        // 暂存区 vs HEAD 树对比（若尚无 HEAD 则使用 None 视为空树）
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
        // 工作区 vs 暂存区对比（开启 include_untracked 以支持未跟踪文件）
        diff_opts.include_untracked(true).recurse_untracked_dirs(true);
        repo.diff_index_to_workdir(Some(&index), Some(&mut diff_opts))
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("生成工作区 Diff 失败: {}", norm_path),
                    e.message().to_string(),
                )
            })?
    };

    if diff.deltas().len() == 0 {
        return Ok(FileDiff {
            file_path: norm_path,
            old_file_path: None,
            is_binary: false,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
        });
    }

    let delta = diff.deltas().next().unwrap();
    let is_binary = check_is_binary(&repo, &norm_path, staged, delta.flags());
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
        });
    }

    let patch = match Patch::from_diff(&diff, 0) {
        Ok(Some(p)) => p,
        Ok(None) => {
            // 当无文本差异 Patch 时，若原为二进制文件则保留二进制状态
            let preserved_is_binary = is_binary || delta.flags().contains(DiffFlags::BINARY);
            return Ok(FileDiff {
                file_path: norm_path,
                old_file_path,
                is_binary: preserved_is_binary,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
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
            });
        }
    };

    let mut hunks = Vec::new();
    let mut total_additions = 0;
    let mut total_deletions = 0;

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

            let content = String::from_utf8_lossy(line.content()).to_string();

            lines.push(DiffLine {
                line_type,
                old_lineno: line.old_lineno(),
                new_lineno: line.new_lineno(),
                content,
            });
        }

        hunks.push(DiffHunk {
            header,
            old_start: hunk.old_start(),
            old_lines: hunk.old_lines(),
            new_start: hunk.new_start(),
            new_lines: hunk.new_lines(),
            lines,
        });
    }

    Ok(FileDiff {
        file_path: norm_path,
        old_file_path,
        is_binary: false,
        additions: total_additions,
        deletions: total_deletions,
        hunks,
    })
}
