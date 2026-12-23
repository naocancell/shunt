//! 提交级与标签级高阶 Git 操作模块
//! 覆盖：Checkout Commit（游离检出）、Cherry-pick、Revert、Reset（Soft/Mixed/Hard）及 Tag 增删查

use git2::{Repository, Signature};

use crate::git::cli_fallback::run_git_cli;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::remote_and_branch::validate_ref_name;
use crate::git::status_tracker::get_status;
use crate::git::types::{OperationResult, ResetMode, TagItem};

/// 解析并校验目标提交对象，返回完整 40 位 SHA 与是否为合并提交
fn resolve_commit(repo_path: &str, commit_id: &str) -> Result<(String, bool), GitError> {
    let clean = validate_ref_name(commit_id, "提交 SHA")?;
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;
    let obj = repo.revparse_single(&clean).map_err(|e| {
        GitError::with_details(
            GitErrorCode::CommitNotFound,
            format!("未找到指定的提交: {}", clean),
            e.message().to_string(),
        )
    })?;
    let commit = obj.peel_to_commit().map_err(|_| {
        GitError::new(GitErrorCode::CommitNotFound, "目标对象不是有效 Commit")
    })?;
    Ok((commit.id().to_string(), commit.parent_count() > 1))
}

/// 游离检出指定提交（Detached HEAD）
pub fn checkout_commit(repo_path: &str, commit_id: &str) -> Result<String, GitError> {
    let (full_sha, _) = resolve_commit(repo_path, commit_id)?;
    run_git_cli(repo_path, &["checkout", "--detach", &full_sha]).map_err(|e| {
        let details = e.details.clone().unwrap_or_default();
        if details.contains("would be overwritten by checkout")
            || details.contains("Please commit your changes or stash them")
        {
            return GitError::with_details(
                GitErrorCode::DirtyWorktree,
                "工作区存在未提交改动，无法检出目标提交，请先提交或 Stash",
                details,
            );
        }
        e
    })
}

/// 将指定提交拣选（Cherry-pick）到当前分支；若冲突返回 has_conflicts=true 保留现场
pub fn cherry_pick_commit(repo_path: &str, commit_id: &str) -> Result<OperationResult, GitError> {
    let (full_sha, is_merge) = resolve_commit(repo_path, commit_id)?;
    let short_sha: String = full_sha.chars().take(7).collect();
    let args: Vec<&str> = if is_merge {
        vec!["cherry-pick", "-m", "1", &full_sha]
    } else {
        vec!["cherry-pick", &full_sha]
    };

    match run_git_cli(repo_path, &args) {
        Ok(out) => {
            let msg = out.trim();
            Ok(OperationResult {
                success: true,
                has_conflicts: false,
                message: if msg.is_empty() {
                    format!("已成功 Cherry-pick 提交 {}", short_sha)
                } else {
                    msg.to_string()
                },
            })
        }
        Err(e) => {
            let details = e.details.clone().unwrap_or_default();
            if let Ok(st) = get_status(repo_path) {
                if st.has_conflicts {
                    return Ok(OperationResult {
                        success: false,
                        has_conflicts: true,
                        message: format!(
                            "Cherry-pick 提交 {} 产生 {} 个冲突文件，请解决后提交或中止操作",
                            short_sha,
                            st.conflicted.len()
                        ),
                    });
                }
            }
            if details.contains("your local changes would be overwritten")
                || details.contains("Please commit your changes or stash them")
            {
                return Err(GitError::with_details(
                    GitErrorCode::DirtyWorktree,
                    "工作区存在未提交改动，无法执行 Cherry-pick",
                    details,
                ));
            }
            Err(e)
        }
    }
}

/// 生成逆向提交以撤销指定历史提交（Revert）；合并提交自动附带 `-m 1`
pub fn revert_commit(repo_path: &str, commit_id: &str) -> Result<OperationResult, GitError> {
    let (full_sha, is_merge) = resolve_commit(repo_path, commit_id)?;
    let short_sha: String = full_sha.chars().take(7).collect();
    let args: Vec<&str> = if is_merge {
        vec!["revert", "--no-edit", "-m", "1", &full_sha]
    } else {
        vec!["revert", "--no-edit", &full_sha]
    };

    match run_git_cli(repo_path, &args) {
        Ok(out) => {
            let msg = out.trim();
            Ok(OperationResult {
                success: true,
                has_conflicts: false,
                message: if msg.is_empty() {
                    format!("已成功 Revert 提交 {}", short_sha)
                } else {
                    msg.to_string()
                },
            })
        }
        Err(e) => {
            let details = e.details.clone().unwrap_or_default();
            if let Ok(st) = get_status(repo_path) {
                if st.has_conflicts {
                    return Ok(OperationResult {
                        success: false,
                        has_conflicts: true,
                        message: format!(
                            "Revert 提交 {} 产生 {} 个冲突文件，请解决后提交或中止操作",
                            short_sha,
                            st.conflicted.len()
                        ),
                    });
                }
            }
            if details.contains("your local changes would be overwritten")
                || details.contains("Please commit your changes or stash them")
            {
                return Err(GitError::with_details(
                    GitErrorCode::DirtyWorktree,
                    "工作区存在未提交改动，无法执行 Revert",
                    details,
                ));
            }
            Err(e)
        }
    }
}

/// 将当前分支重置到目标提交（支持 Soft / Mixed / Hard）
pub fn reset_to_commit(
    repo_path: &str,
    commit_id: &str,
    mode: ResetMode,
) -> Result<OperationResult, GitError> {
    let (full_sha, _) = resolve_commit(repo_path, commit_id)?;
    let short_sha: String = full_sha.chars().take(7).collect();
    let (flag, mode_label) = match mode {
        ResetMode::Soft => ("--soft", "Soft"),
        ResetMode::Mixed => ("--mixed", "Mixed"),
        ResetMode::Hard => ("--hard", "Hard"),
    };

    let out = run_git_cli(repo_path, &["reset", flag, &full_sha])?;
    let trimmed = out.trim();
    Ok(OperationResult {
        success: true,
        has_conflicts: false,
        message: if trimmed.is_empty() {
            format!("已将当前分支 {} Reset 至 {}", mode_label, short_sha)
        } else {
            trimmed.to_string()
        },
    })
}

/// 列出仓库中全部标签（同时准确支持轻量标签与附注标签，按时间戳降序排列）
pub fn list_tags(repo_path: &str) -> Result<Vec<TagItem>, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let mut tags = Vec::new();
    let refs = repo.references_glob("refs/tags/*").map_err(GitError::from)?;

    for reference in refs.flatten() {
        let name = match reference.shorthand() {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => continue,
        };

        let target_commit = match reference.peel_to_commit() {
            Ok(c) => c,
            Err(_) => continue, // 跳过指向非 Commit 对象的特殊标签
        };
        let target_sha = target_commit.id().to_string();

        // 判断是否为附注标签（Tag Object）
        let direct_obj = reference.target().and_then(|oid| repo.find_object(oid, None).ok());
        if let Some(tag_obj) = direct_obj.as_ref().and_then(|o| o.as_tag()) {
            let tagger = tag_obj.tagger();
            let tagger_name = tagger.as_ref().and_then(|s| s.name().map(ToString::to_string));
            let timestamp = tagger
                .as_ref()
                .map(|s| s.when().seconds())
                .or_else(|| Some(target_commit.time().seconds()));
            let message = tag_obj
                .message()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty());

            tags.push(TagItem {
                name,
                target_sha,
                is_annotated: true,
                message,
                tagger_name,
                timestamp,
            });
        } else {
            tags.push(TagItem {
                name,
                target_sha,
                is_annotated: false,
                message: None,
                tagger_name: target_commit.author().name().map(ToString::to_string),
                timestamp: Some(target_commit.time().seconds()),
            });
        }
    }

    tags.sort_by(|a, b| {
        b.timestamp
            .unwrap_or(0)
            .cmp(&a.timestamp.unwrap_or(0))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(tags)
}

/// 创建轻量标签或附注标签（目标默认为 HEAD；名称冲突时返回 TagExists）
pub fn create_tag(
    repo_path: &str,
    name: &str,
    target_sha: Option<&str>,
    message: Option<&str>,
) -> Result<TagItem, GitError> {
    let tag_name = validate_ref_name(name, "标签名")?;
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let full_ref = format!("refs/tags/{}", tag_name);
    if repo.find_reference(&full_ref).is_ok() {
        return Err(GitError::new(
            GitErrorCode::TagExists,
            format!("标签 '{}' 已存在", tag_name),
        ));
    }

    let target_spec = target_sha
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("HEAD");
    if target_spec != "HEAD" {
        validate_ref_name(target_spec, "目标提交")?;
    }

    let obj = repo.revparse_single(target_spec).map_err(|e| {
        GitError::with_details(
            GitErrorCode::CommitNotFound,
            format!("未找到目标提交: {}", target_spec),
            e.message().to_string(),
        )
    })?;
    let commit = obj.peel_to_commit().map_err(|_| {
        GitError::new(GitErrorCode::CommitNotFound, "目标对象不是有效提交")
    })?;
    let commit_obj = commit.as_object();
    let commit_sha = commit.id().to_string();

    let clean_msg = message.map(str::trim).filter(|s| !s.is_empty());
    if let Some(msg) = clean_msg {
        let config = repo.config().ok();
        let sig_name = config
            .as_ref()
            .and_then(|c| c.get_string("user.name").ok())
            .unwrap_or_else(|| "Shunt User".to_string());
        let sig_email = config
            .as_ref()
            .and_then(|c| c.get_string("user.email").ok())
            .unwrap_or_else(|| "user@shunt.local".to_string());
        let tagger = Signature::now(&sig_name, &sig_email).map_err(GitError::from)?;

        repo.tag(&tag_name, commit_obj, &tagger, msg, false)
            .map_err(GitError::from)?;

        Ok(TagItem {
            name: tag_name,
            target_sha: commit_sha,
            is_annotated: true,
            message: Some(msg.to_string()),
            tagger_name: Some(sig_name),
            timestamp: Some(tagger.when().seconds()),
        })
    } else {
        repo.tag_lightweight(&tag_name, commit_obj, false)
            .map_err(GitError::from)?;

        Ok(TagItem {
            name: tag_name,
            target_sha: commit_sha,
            is_annotated: false,
            message: None,
            tagger_name: commit.author().name().map(ToString::to_string),
            timestamp: Some(commit.time().seconds()),
        })
    }
}

/// 删除本地标签
pub fn delete_tag(repo_path: &str, name: &str) -> Result<String, GitError> {
    let tag_name = validate_ref_name(name, "标签名")?;
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    repo.tag_delete(&tag_name).map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            format!("删除标签 '{}' 失败", tag_name),
            e.message().to_string(),
        )
    })?;

    Ok(format!("已删除标签 '{}'", tag_name))
}
