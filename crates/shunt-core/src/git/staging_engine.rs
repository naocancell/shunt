use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use git2::build::CheckoutBuilder;
use git2::{IndexAddOption, ObjectType, Repository, Signature};

use crate::git::cli_fallback::{run_git_cli_with_stdin, DEFAULT_GIT_CLI_TIMEOUT};
use crate::git::error::{GitError, GitErrorCode};
use crate::git::path_utils::{is_path_symlink, resolve_safe_workdir_path, validate_relative_path};
use crate::git::status_tracker::{get_status, get_status_with_repo};
use crate::git::types::{CommitGraphConnection, CommitNode, GitCommitRef, RepoStatus};

/// 收集指定目录前缀下所有可安全操作的相对文件路径（用于支持 VS Code 文件树目录级操作）
fn collect_matching_paths_from_status(status: &RepoStatus, dir_prefix: &str, include_staged: bool) -> Vec<String> {
    let prefix_slash = format!("{}/", dir_prefix.trim_end_matches('/'));
    let mut set = BTreeSet::new();
    if include_staged {
        for item in &status.staged {
            if item.path == dir_prefix || item.path.starts_with(&prefix_slash) {
                set.insert(item.path.clone());
            }
        }
    } else {
        for item in status
            .unstaged
            .iter()
            .chain(status.untracked.iter())
            .chain(status.conflicted.iter())
        {
            if item.path == dir_prefix || item.path.starts_with(&prefix_slash) {
                set.insert(item.path.clone());
            }
        }
    }
    set.into_iter().collect()
}

/// 安全删除单个未跟踪路径（绝不通过 symlink 删除外部目录或文件）
fn safe_remove_untracked_path(workdir: &Path, clean_str: &str, full_path: &Path) -> Result<(), GitError> {
    if !full_path.starts_with(workdir) || full_path == workdir {
        return Err(GitError::new(
            GitErrorCode::InvalidPath,
            format!("非法的文件相对路径: {}", clean_str),
        ));
    }

    let meta = match fs::symlink_metadata(full_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(GitError::from(e)),
    };

    // 如果是符号链接，仅删除链接本身，严禁追踪删除指向的目标
    if meta.file_type().is_symlink() {
        let res = fs::remove_file(full_path).or_else(|_| fs::remove_dir(full_path));
        return res.map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                GitError::new(GitErrorCode::FileLocked, format!("符号链接被占用锁定: {}", clean_str))
            } else {
                GitError::from(e)
            }
        });
    }

    if meta.is_dir() {
        // 仅清理空目录；目录内未跟踪文件由上层逐文件安全删除，防止误删已跟踪文件
        let _ = fs::remove_dir(full_path);
        return Ok(());
    }

    fs::remove_file(full_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            GitError::new(GitErrorCode::FileLocked, format!("文件被占用锁定: {}", clean_str))
        } else {
            GitError::from(e)
        }
    })
}

/// 暂存一个或多个文件（支持安全目录路径自动展开）
pub fn stage_files(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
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

    // 全量前置原子预校验 (All-or-Nothing Fail-Fast)：在向索引写入前确保所有路径严格安全
    let mut resolved_paths = Vec::new();
    for p_str in paths {
        let trimmed = p_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (clean_rel, full_path) = resolve_safe_workdir_path(workdir, p_str)?;
        resolved_paths.push((clean_rel, full_path));
    }

    // 预读取一次状态，用于目录路径安全展开
    let needs_expand = resolved_paths
        .iter()
        .any(|(_, full)| !is_path_symlink(full) && full.is_dir());
    let current_status = if needs_expand {
        Some(get_status_with_repo(&repo)?)
    } else {
        None
    };

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    for (clean_str, full_path) in resolved_paths {
        if !full_path.starts_with(workdir) || full_path == workdir {
            return Err(GitError::new(
                GitErrorCode::InvalidPath,
                format!("非法的文件相对路径: {}", clean_str),
            ));
        }

        // 目录节点展开：收集该目录下所有工作区变更与未跟踪文件逐一安全暂存
        if !is_path_symlink(&full_path) && full_path.is_dir() {
            if let Some(ref st) = current_status {
                let expanded = collect_matching_paths_from_status(st, &clean_str, false);
                for sub_rel in expanded {
                    let (sub_clean, sub_full) = resolve_safe_workdir_path(workdir, &sub_rel)?;
                    let rel_p = Path::new(&sub_clean);
                    if sub_full.exists() || is_path_symlink(&sub_full) {
                        index.add_path(rel_p).map_err(|e| {
                            GitError::with_details(
                                GitErrorCode::Git2Error,
                                format!("暂存文件失败: {}", sub_clean),
                                e.message().to_string(),
                            )
                        })?;
                    } else {
                        let _ = index.remove_path(rel_p);
                    }
                }
            }
            continue;
        }

        let rel_path = Path::new(&clean_str);
        if full_path.exists() || is_path_symlink(&full_path) {
            index.add_path(rel_path).map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    format!("暂存文件失败: {}", clean_str),
                    e.message().to_string(),
                )
            })?;
        } else {
            // 若该路径是一个整体被物理删除的目录，同步移除 index 中该目录前缀下全部条目
            let dir_prefix = format!("{}/", clean_str);
            let deleted_children: Vec<String> = index
                .iter()
                .filter_map(|e| {
                    let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
                    if p.starts_with(&dir_prefix) {
                        Some(p)
                    } else {
                        None
                    }
                })
                .collect();
            if deleted_children.is_empty() {
                let _ = index.remove_path(rel_path);
            } else {
                for child in deleted_children {
                    let _ = index.remove_path(Path::new(&child));
                }
            }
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

/// 暂存所有工作区修改与未跟踪新文件
pub fn stage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    // 添加修改与未跟踪文件
    index
        .add_all(["*"].iter(), IndexAddOption::DEFAULT, None)
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "批量添加文件至暂存区失败",
                e.message().to_string(),
            )
        })?;

    // 同步工作区已删除的文件状态
    index.update_all(["*"].iter(), None).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "批量同步删除状态至暂存区失败",
            e.message().to_string(),
        )
    })?;

    index.write().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "写入暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    get_status_with_repo(&repo)
}

/// 撤销暂存一个或多个文件（支持安全目录路径展开）
pub fn unstage_files(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    // 全量前置原子预校验 (All-or-Nothing Fail-Fast)
    let mut clean_paths = Vec::new();
    for p_str in paths {
        let trimmed = p_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clean_rel = validate_relative_path(p_str)?;
        clean_paths.push(clean_rel);
    }

    if clean_paths.is_empty() {
        return get_status_with_repo(&repo);
    }

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok());

    if let Some(head) = head_commit {
        // 先展开目录路径为精确文件集合，避免 pathspec 中出现 [] 等通配符失效
        let status = get_status_with_repo(&repo)?;
        let mut target_paths = Vec::new();
        for p in &clean_paths {
            let expanded = collect_matching_paths_from_status(&status, p, true);
            if expanded.is_empty() {
                target_paths.push(p.clone());
            } else {
                target_paths.extend(expanded);
            }
        }
        repo.reset_default(Some(&head), target_paths.iter())
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "撤销暂存区文件失败",
                    e.message().to_string(),
                )
            })?;
    } else {
        // 边界状态：仓库初次提交前（尚无 HEAD），按精确路径或目录前缀从 index 移除
        let mut index = repo.index().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "获取暂存区索引失败",
                e.message().to_string(),
            )
        })?;

        for clean_str in &clean_paths {
            let dir_prefix = format!("{}/", clean_str);
            let to_remove: Vec<String> = index
                .iter()
                .filter_map(|e| {
                    let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
                    if p == *clean_str || p.starts_with(&dir_prefix) {
                        Some(p)
                    } else {
                        None
                    }
                })
                .collect();
            for p in to_remove {
                let _ = index.remove_path(Path::new(&p));
            }
        }

        index.write().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "写入暂存区索引失败",
                e.message().to_string(),
            )
        })?;
    }

    get_status_with_repo(&repo)
}

/// 撤销所有已暂存的内容
pub fn unstage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok());

    if let Some(head) = head_commit {
        repo.reset(&head, git2::ResetType::Mixed, None)
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "全部撤销暂存失败",
                    e.message().to_string(),
                )
            })?;
    } else {
        let mut index = repo.index().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "获取暂存区索引失败",
                e.message().to_string(),
            )
        })?;
        index.clear().map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "清空暂存区失败",
                e.message().to_string(),
            )
        })?;
        index.write().map_err(|e| {
            GitError::with_details(
                GitErrorCode::IndexLocked,
                "写入暂存区索引失败",
                e.message().to_string(),
            )
        })?;
    }

    get_status_with_repo(&repo)
}

/// 丢弃工作区变动（恢复修改或安全删除未跟踪新文件；支持目录安全展开，严禁对含已跟踪文件的目录执行 remove_dir_all）
pub fn discard_changes(repo_path: &str, paths: &[String]) -> Result<RepoStatus, GitError> {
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

    // 全量前置原子预校验 (All-or-Nothing Fail-Fast)
    let mut resolved_paths = Vec::new();
    for p_str in paths {
        let trimmed = p_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (clean_rel, full_path) = resolve_safe_workdir_path(workdir, p_str)?;
        resolved_paths.push((clean_rel, full_path));
    }

    if resolved_paths.is_empty() {
        return get_status_with_repo(&repo);
    }

    // 预取状态以便安全展开目录内的未跟踪文件列表
    let status_snapshot = get_status_with_repo(&repo)?;
    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    for (clean_str, full_path) in resolved_paths {
        let rel_path = Path::new(&clean_str);
        let dir_prefix = format!("{}/", clean_str);

        // 检查 index 中是否存在该目录前缀下的已跟踪文件
        let tracked_under_dir: Vec<String> = index
            .iter()
            .filter_map(|e| {
                let p = String::from_utf8_lossy(&e.path).replace('\\', "/");
                if p.starts_with(&dir_prefix) {
                    Some(p)
                } else {
                    None
                }
            })
            .collect();

        let untracked_under_dir: Vec<String> = status_snapshot
            .untracked
            .iter()
            .filter(|i| i.path.starts_with(&dir_prefix))
            .map(|i| i.path.clone())
            .collect();

        let is_dir_operation = (!is_path_symlink(&full_path) && full_path.is_dir())
            || !tracked_under_dir.is_empty()
            || !untracked_under_dir.is_empty();

        if index.get_path(rel_path, 0).is_some() {
            // 单文件且已跟踪：从 index 强制还原至工作区
            let mut checkout_opts = CheckoutBuilder::new();
            checkout_opts.force().disable_pathspec_match(true).path(rel_path);
            repo.checkout_index(Some(&mut index), Some(&mut checkout_opts))
                .map_err(|e| {
                    GitError::with_details(
                        GitErrorCode::Git2Error,
                        format!("还原工作区修改失败: {}", clean_str),
                        e.message().to_string(),
                    )
                })?;
        } else if is_dir_operation {
            // 目录级安全丢弃：
            // 1. 仅从 index 还原该目录下所有已跟踪文件
            if !tracked_under_dir.is_empty() {
                let mut checkout_opts = CheckoutBuilder::new();
                checkout_opts.force().disable_pathspec_match(true);
                for tracked_rel in &tracked_under_dir {
                    checkout_opts.path(Path::new(tracked_rel));
                }
                repo.checkout_index(Some(&mut index), Some(&mut checkout_opts))
                    .map_err(|e| {
                        GitError::with_details(
                            GitErrorCode::Git2Error,
                            format!("还原目录内已跟踪文件失败: {}", clean_str),
                            e.message().to_string(),
                        )
                    })?;
            }
            // 2. 逐个安全删除该目录下未跟踪文件（严禁直接 remove_dir_all）
            for untracked_rel in &untracked_under_dir {
                let (u_clean, u_full) = resolve_safe_workdir_path(workdir, untracked_rel)?;
                safe_remove_untracked_path(workdir, &u_clean, &u_full)?;
                // 清理变空的父级子目录（仅 remove_dir 空目录，不会影响任何剩余文件）
                let mut parent = u_full.parent();
                while let Some(p) = parent {
                    if p == workdir || !p.starts_with(workdir) {
                        break;
                    }
                    if fs::remove_dir(p).is_err() {
                        break;
                    }
                    parent = p.parent();
                }
            }
            // 若该目录本身完全为空（且不含已跟踪文件），可安全尝试删除空目录
            if tracked_under_dir.is_empty() {
                let _ = fs::remove_dir(&full_path);
            }
        } else if full_path.exists() || is_path_symlink(&full_path) {
            // 单个未跟踪文件或符号链接：安全删除
            safe_remove_untracked_path(workdir, &clean_str, &full_path)?;
        }
    }

    get_status_with_repo(&repo)
}

/// 标准化 Hunk 补丁文本，确保包含有效的 diff/---/+++ 标头及末尾换行
fn normalize_hunk_patch(clean_rel: &str, raw_patch: &str) -> Result<String, GitError> {
    let trimmed = raw_patch.trim();
    if trimmed.is_empty() || !trimmed.contains("@@") {
        return Err(GitError::new(
            GitErrorCode::InvalidPath,
            "无效的 Hunk 补丁内容：缺少标准 @@ 块头",
        ));
    }

    let has_header = raw_patch.lines().any(|l| l.starts_with("--- "))
        && raw_patch.lines().any(|l| l.starts_with("+++ "));

    let mut normalized = if has_header {
        raw_patch.replace("\r\n", "\n")
    } else {
        format!(
            "diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n{body}",
            p = clean_rel,
            body = raw_patch.replace("\r\n", "\n").trim_start_matches('\n')
        )
    };

    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }

    Ok(normalized)
}

/// 内部通用 Hunk 应用执行器
fn apply_hunk_internal(
    repo_path: &str,
    file_path: &str,
    patch: &str,
    git_args: &[&str],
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
    let (clean_rel, _) = resolve_safe_workdir_path(workdir, file_path)?;
    let full_patch = normalize_hunk_patch(&clean_rel, patch)?;

    run_git_cli_with_stdin(
        repo_path,
        git_args,
        full_patch.as_bytes(),
        DEFAULT_GIT_CLI_TIMEOUT,
    )?;

    get_status(repo_path)
}

/// Hunk 级暂存：将指定单个 Hunk 补丁应用至暂存区（Index）
pub fn stage_hunk(repo_path: &str, file_path: &str, patch: &str) -> Result<RepoStatus, GitError> {
    apply_hunk_internal(
        repo_path,
        file_path,
        patch,
        &["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"],
    )
}

/// Hunk 级取消暂存：将指定单个 Hunk 从暂存区反向撤回
pub fn unstage_hunk(repo_path: &str, file_path: &str, patch: &str) -> Result<RepoStatus, GitError> {
    apply_hunk_internal(
        repo_path,
        file_path,
        patch,
        &[
            "apply",
            "--cached",
            "--reverse",
            "--unidiff-zero",
            "--whitespace=nowarn",
            "-",
        ],
    )
}

/// Hunk 级丢弃：将指定单个 Hunk 从工作区反向撤回
pub fn discard_hunk(repo_path: &str, file_path: &str, patch: &str) -> Result<RepoStatus, GitError> {
    apply_hunk_internal(
        repo_path,
        file_path,
        patch,
        &["apply", "--reverse", "--unidiff-zero", "--whitespace=nowarn", "-"],
    )
}

/// 执行原子提交（兼容原有 4 参数签名，默认 amend = false）
pub fn commit(
    repo_path: &str,
    message: &str,
    author_name: Option<&str>,
    author_email: Option<&str>,
) -> Result<CommitNode, GitError> {
    commit_with_options(repo_path, message, author_name, author_email, false)
}

/// 执行原子提交（支持冲突显式拦截与 amend 修正最近一次提交）
pub fn commit_with_options(
    repo_path: &str,
    message: &str,
    author_name: Option<&str>,
    author_email: Option<&str>,
    amend: bool,
) -> Result<CommitNode, GitError> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err(GitError::new(
            GitErrorCode::EmptyCommitMessage,
            "提交说明不能为空",
        ));
    }

    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let mut index = repo.index().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IndexLocked,
            "获取暂存区索引失败",
            e.message().to_string(),
        )
    })?;

    // 显式拦截未解决冲突，返回结构化 MergeConflict 错误码
    if index.has_conflicts() {
        return Err(GitError::new(
            GitErrorCode::MergeConflict,
            "存在尚未解决的合并冲突文件，请先解决冲突并暂存后再提交",
        ));
    }

    let tree_oid = index.write_tree().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "生成 Git 树对象失败",
            e.message().to_string(),
        )
    })?;

    let tree = repo.find_tree(tree_oid).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "查找 Git 树对象失败",
            e.message().to_string(),
        )
    })?;

    let head_commit = repo
        .head()
        .ok()
        .and_then(|h| h.peel(ObjectType::Commit).ok())
        .and_then(|obj| obj.into_commit().ok());

    // 检查是否有合并中的父节点 (MERGE_HEAD)
    let merge_head_oid = repo
        .find_reference("MERGE_HEAD")
        .ok()
        .and_then(|r| r.target());

    // 解析签名作者与邮箱：空白输入视为未提供，回退到仓库 git 配置
    let config = repo.config().ok();
    let clean = |s: Option<&str>| s.map(|v| v.trim()).filter(|v| !v.is_empty()).map(|v| v.to_string());
    let final_name = clean(author_name)
        .or_else(|| config.as_ref().and_then(|c| c.get_string("user.name").ok()))
        .unwrap_or_else(|| "Shunt User".to_string());

    let final_email = clean(author_email)
        .or_else(|| config.as_ref().and_then(|c| c.get_string("user.email").ok()))
        .unwrap_or_else(|| "user@shunt.local".to_string());

    let signature = Signature::now(&final_name, &final_email).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "生成 Git 提交签名失败",
            e.message().to_string(),
        )
    })?;

    let (commit_oid, parent_shas) = if amend {
        let head = head_commit.as_ref().ok_or_else(|| {
            GitError::new(GitErrorCode::CommitNotFound, "尚无历史提交，无法执行 Amend 修正")
        })?;
        let amended_oid = head
            .amend(
                Some("HEAD"),
                Some(&signature),
                Some(&signature),
                None,
                Some(msg),
                Some(&tree),
            )
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "执行 Amend 修正提交失败",
                    e.message().to_string(),
                )
            })?;
        let p_shas: Vec<String> = head.parents().map(|p| p.id().to_string()).collect();
        (amended_oid, p_shas)
    } else {
        // 空提交防护：当首个提交暂存区为空，或非合并状态且树与 HEAD 树完全相同时拦截
        let is_empty_staged = (head_commit.is_none() && index.is_empty())
            || (merge_head_oid.is_none()
                && head_commit.as_ref().map(|p| p.tree_id()) == Some(tree_oid));
        if is_empty_staged {
            return Err(GitError::new(
                GitErrorCode::EmptyIndex,
                "Cannot create an empty commit without staged changes",
            ));
        }

        let mut parents = Vec::new();
        if let Some(ref parent) = head_commit {
            parents.push(parent);
        }

        let merge_commit_obj = if let Some(m_oid) = merge_head_oid {
            repo.find_commit(m_oid).ok()
        } else {
            None
        };

        if let Some(ref m_commit) = merge_commit_obj {
            parents.push(m_commit);
        }

        let oid = repo
            .commit(
                Some("HEAD"),
                &signature,
                &signature,
                msg,
                &tree,
                &parents,
            )
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::Git2Error,
                    "写入 Commit 失败",
                    e.message().to_string(),
                )
            })?;

        // 若此前处于 Merge / CherryPick / Revert 中间态，提交成功后清理状态文件
        if matches!(
            repo.state(),
            git2::RepositoryState::Merge
                | git2::RepositoryState::CherryPick
                | git2::RepositoryState::CherryPickSequence
                | git2::RepositoryState::Revert
                | git2::RepositoryState::RevertSequence
        ) {
            let _ = repo.cleanup_state();
        }

        let p_shas: Vec<String> = parents.iter().map(|p| p.id().to_string()).collect();
        (oid, p_shas)
    };

    let connections: Vec<CommitGraphConnection> = parent_shas
        .iter()
        .map(|p_sha| CommitGraphConnection {
            parent_sha: p_sha.clone(),
            from_lane: 0,
            to_lane: 0,
        })
        .collect();

    let sha_str = commit_oid.to_string();
    let short_sha = sha_str.chars().take(7).collect();
    let summary = msg.lines().next().unwrap_or("").to_string();

    Ok(CommitNode {
        sha: sha_str,
        short_sha,
        summary,
        message: msg.to_string(),
        author_name: final_name,
        author_email: final_email,
        timestamp: signature.when().seconds(),
        parent_shas,
        lane: 0,
        connections,
        refs: vec![GitCommitRef {
            name: "HEAD".to_string(),
            is_head: true,
            is_remote: false,
            is_tag: false,
        }],
    })
}
