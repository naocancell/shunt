/**
 * 远程同步与分支高级管理模块
 * 封装分支切换、创建、重命名、合并、删除，远程 Push、Pull、Fetch 以及 Stash 储藏操作
 * 基于系统原生 Git CLI 与 libgit2，无缝复用本地 SSH 密钥与凭据管理器
 */

use std::cell::RefCell;
use git2::{Delta, DiffFindOptions, Repository};

use crate::git::cli_fallback::run_git_cli;
use crate::git::error::{GitError, GitErrorCode};
use crate::git::status_tracker::get_status;
use crate::git::types::{CommitChangedFile, FileDeltaStatus, OperationResult, StashEntry};

/// 校验分支名/远端名/引用名，彻底防御 Git CLI 选项注入（如以 `-` 开头的参数）与非法字符
pub fn validate_ref_name(raw: &str, label: &str) -> Result<String, GitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(GitError::new(
            GitErrorCode::InvalidPath,
            format!("{}不能为空", label),
        ));
    }
    if trimmed.starts_with('-')
        || trimmed.contains('\0')
        || trimmed.contains("..")
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(GitError::new(
            GitErrorCode::InvalidPath,
            format!("非法的{}: {}", label, raw),
        ));
    }
    Ok(trimmed.to_string())
}

/// 切换检出分支（支持本地分支与远程分支）
pub fn checkout_branch(repo_path: &str, branch: &str) -> Result<String, GitError> {
    let branch = validate_ref_name(branch, "分支名")?;

    // 若检出远程分支（如 origin/feat-1），如果本地已有 feat-1 则切换，否则基于远程创建本地分支
    if let Some((_, local_name)) = branch.split_once('/') {
        let is_known_remote = get_remotes(repo_path)
            .map(|remotes| remotes.iter().any(|r| branch.starts_with(&format!("{}/", r))))
            .unwrap_or_else(|_| branch.starts_with("origin/") || branch.starts_with("upstream/"));
        if is_known_remote && !local_name.is_empty() {
            let local_safe = validate_ref_name(local_name, "本地分支名")?;
            match run_git_cli(repo_path, &["checkout", &local_safe, "--"]) {
                Ok(out) => return Ok(out),
                Err(_) => {
                    return run_git_cli(repo_path, &["checkout", "--track", &branch, "--"]);
                }
            }
        }
    }

    run_git_cli(repo_path, &["checkout", &branch, "--"]).map_err(|e| {
        let details = e.details.clone().unwrap_or_default();
        if details.contains("would be overwritten by checkout")
            || details.contains("Please commit your changes or stash them")
        {
            return GitError::with_details(
                GitErrorCode::DirtyWorktree,
                "工作区存在未提交改动，切换分支会覆盖本地修改，请先提交或 Stash",
                details,
            );
        }
        e
    })
}

/// 新建分支（兼容旧 3 参数签名，默认基于当前 HEAD）
pub fn create_branch(repo_path: &str, branch: &str, checkout: bool) -> Result<String, GitError> {
    create_branch_with_options(repo_path, branch, checkout, None)
}

/// 新建分支（支持指定起点 start_point，例如任意历史 Commit SHA 或分支名）
pub fn create_branch_with_options(
    repo_path: &str,
    branch: &str,
    checkout: bool,
    start_point: Option<&str>,
) -> Result<String, GitError> {
    let branch = validate_ref_name(branch, "分支名")?;
    let start = match start_point.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sp) => Some(validate_ref_name(sp, "起点引用")?),
        None => None,
    };

    if checkout {
        match start {
            Some(ref sp) => run_git_cli(repo_path, &["checkout", "-b", &branch, sp]),
            None => run_git_cli(repo_path, &["checkout", "-b", &branch]),
        }
    } else {
        match start {
            Some(ref sp) => run_git_cli(repo_path, &["branch", "--", &branch, sp]),
            None => run_git_cli(repo_path, &["branch", "--", &branch]),
        }
    }
}

/// 重命名本地分支
pub fn rename_branch(
    repo_path: &str,
    old_name: &str,
    new_name: &str,
) -> Result<String, GitError> {
    let old_safe = validate_ref_name(old_name, "原分支名")?;
    let new_safe = validate_ref_name(new_name, "新分支名")?;
    run_git_cli(repo_path, &["branch", "-m", "--", &old_safe, &new_safe])
}

/// 合并指定分支到当前分支（若发生冲突不丢失现场，返回 has_conflicts=true 供冲突面板接管）
pub fn merge_branch(
    repo_path: &str,
    branch_name: &str,
    no_ff: bool,
) -> Result<OperationResult, GitError> {
    let branch = validate_ref_name(branch_name, "分支名")?;
    let mut args = vec!["merge"];
    if no_ff {
        args.push("--no-ff");
    }
    args.push(&branch);

    match run_git_cli(repo_path, &args) {
        Ok(out) => {
            let msg = out.trim();
            Ok(OperationResult {
                success: true,
                has_conflicts: false,
                message: if msg.is_empty() {
                    format!("已成功将分支 '{}' 合并到当前分支", branch)
                } else {
                    msg.to_string()
                },
            })
        }
        Err(e) => {
            let details = e.details.clone().unwrap_or_default();
            // 检查是否已进入冲突态：冲突是可恢复状态，返回结构化 OperationResult 让 UI 打开冲突解决器
            if let Ok(status) = get_status(repo_path) {
                if status.has_conflicts {
                    return Ok(OperationResult {
                        success: false,
                        has_conflicts: true,
                        message: format!(
                            "合并分支 '{}' 时产生 {} 个冲突文件，请在冲突解决面板处理后再提交",
                            branch,
                            status.conflicted.len()
                        ),
                    });
                }
            }
            if details.contains("would be overwritten by merge")
                || details.contains("Please commit your changes or stash them")
            {
                return Err(GitError::with_details(
                    GitErrorCode::DirtyWorktree,
                    "工作区存在未提交改动，无法执行合并，请先提交或 Stash",
                    details,
                ));
            }
            if details.contains("You have not concluded your merge")
                || details.contains("Exiting because of an unfinished")
            {
                return Err(GitError::with_details(
                    GitErrorCode::OperationInProgress,
                    "当前存在尚未完成的合并操作，请先完成提交或中止合并",
                    details,
                ));
            }
            Err(e)
        }
    }
}

/// 删除分支（支持安全删除 -d 与强制删除 -D；未合并时返回结构化 BranchNotMerged 并保留兼容 details）
pub fn delete_branch(repo_path: &str, branch: &str, force: bool) -> Result<String, GitError> {
    let branch = validate_ref_name(branch, "分支名")?;

    let flag = if force { "-D" } else { "-d" };
    run_git_cli(repo_path, &["branch", flag, "--", &branch]).map_err(|e| {
        let orig_details = e.details.clone().unwrap_or_default();
        let details_lower = orig_details.to_lowercase();
        let message_lower = e.message.to_lowercase();
        if !force
            && (details_lower.contains("not fully merged")
                || message_lower.contains("not fully merged"))
        {
            // 计算未合并提交数量：git rev-list --count HEAD..{branch}
            let rev_spec = format!("HEAD..{}", branch);
            let count_res = run_git_cli(repo_path, &["rev-list", "--count", &rev_spec]);
            if let Ok(count_output) = count_res {
                let count_str = count_output.trim();
                if !count_str.is_empty() && count_str.chars().all(|c| c.is_ascii_digit()) {
                    return GitError::with_details(
                        GitErrorCode::BranchNotMerged,
                        format!(
                            "分支 '{}' 包含 {} 个未合并的提交，无法安全删除",
                            branch, count_str
                        ),
                        format!("UNMERGED_COUNT:{}; {}", count_str, orig_details),
                    );
                }
            }
            GitError::with_details(
                GitErrorCode::BranchNotMerged,
                format!("分支 '{}' 包含未合并的提交，无法安全删除", branch),
                orig_details,
            )
        } else {
            e
        }
    })
}

/// 获取仓库关联的远程仓库名称列表（如 ["origin"]），无关联时返回空数组
pub fn get_remotes(repo_path: &str) -> Result<Vec<String>, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;
    let remotes = repo.remotes().map_err(GitError::from)?;
    Ok(remotes.iter().flatten().map(|s| s.to_string()).collect())
}

/// 推送到远程仓库
pub fn push(
    repo_path: &str,
    remote: Option<&str>,
    branch: Option<&str>,
    force: bool,
) -> Result<String, GitError> {
    let remote_safe = match remote.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(validate_ref_name(r, "远端名")?),
        None => None,
    };
    let branch_safe = match branch.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => Some(validate_ref_name(b, "分支名")?),
        None => None,
    };

    let mut args: Vec<&str> = vec!["push"];
    if force {
        args.push("--force-with-lease");
    }

    match (remote_safe.as_deref(), branch_safe.as_deref()) {
        (Some(r), Some(b)) => {
            args.push("--");
            args.push(r);
            args.push(b);
        }
        (Some(r), None) => {
            args.push("--");
            args.push(r);
        }
        _ => {}
    }

    run_git_cli(repo_path, &args)
}

/// 从远程仓库拉取（仅快进：能快进则同步，分叉时直接报错且不触碰工作区）
pub fn pull(
    repo_path: &str,
    remote: Option<&str>,
    branch: Option<&str>,
) -> Result<String, GitError> {
    let remote_safe = match remote.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(validate_ref_name(r, "远端名")?),
        None => None,
    };
    let branch_safe = match branch.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => Some(validate_ref_name(b, "分支名")?),
        None => None,
    };

    let mut args: Vec<&str> = vec!["pull", "--ff-only"];
    match (remote_safe.as_deref(), branch_safe.as_deref()) {
        (Some(r), Some(b)) => {
            args.push("--");
            args.push(r);
            args.push(b);
        }
        (Some(r), None) => {
            args.push("--");
            args.push(r);
        }
        _ => {}
    }

    match run_git_cli(repo_path, &args) {
        Ok(out) => Ok(out),
        Err(e) => {
            let details = e.details.clone().unwrap_or_default();
            if details.contains("Not possible to fast-forward") {
                return Err(GitError::with_details(
                    GitErrorCode::Git2Error,
                    "本地与远端已分叉，无法快进合并，工作区未做任何改动。如需同步请先变基或手动合并。",
                    details,
                ));
            }
            Err(e)
        }
    }
}

/// 从远程抓取更新
pub fn fetch(repo_path: &str, remote: Option<&str>) -> Result<String, GitError> {
    let remote_safe = match remote.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(validate_ref_name(r, "远端名")?),
        None => None,
    };

    let mut args: Vec<&str> = vec!["fetch", "--prune"];
    if let Some(ref r) = remote_safe {
        args.push("--");
        args.push(r);
    } else {
        args.push("--all");
    }

    run_git_cli(repo_path, &args)
}

/// 暂存工作区修改到 Stash 储藏区
pub fn stash_save(
    repo_path: &str,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<String, GitError> {
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("-u");
    }
    if let Some(msg) = message {
        if !msg.trim().is_empty() {
            args.push("-m");
            args.push(msg);
        }
    }

    run_git_cli(repo_path, &args)
}

/// 弹出并应用最近的 Stash 储藏
pub fn stash_pop(repo_path: &str, index: Option<usize>) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{}}}", index.unwrap_or(0));
    run_git_cli(repo_path, &["stash", "pop", &stash_ref])
}

/// 应用指定 Stash 储藏（保留该 Stash 条目）
pub fn stash_apply(repo_path: &str, index: usize) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{}}}", index);
    run_git_cli(repo_path, &["stash", "apply", &stash_ref])
}

/// 删除指定 Stash 储藏条目
pub fn stash_drop(repo_path: &str, index: usize) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{}}}", index);
    run_git_cli(repo_path, &["stash", "drop", &stash_ref])
}

/// 获取当前仓库的原始 Stash 储藏列表（兼容旧命令）
pub fn stash_list(repo_path: &str) -> Result<Vec<String>, GitError> {
    let output = run_git_cli(repo_path, &["stash", "list"])?;
    let list = output
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    Ok(list)
}

/// 解析 Stash 摘要中的分支名与描述消息（如 "WIP on main: abc1234 msg" 或 "On main: custom"）
fn parse_stash_subject(subject: &str) -> (String, String) {
    let trimmed = subject.trim();
    if let Some(rest) = trimmed
        .strip_prefix("WIP on ")
        .or_else(|| trimmed.strip_prefix("On "))
    {
        if let Some((br, msg)) = rest.split_once(':') {
            return (br.trim().to_string(), msg.trim().to_string());
        }
    }
    (String::new(), trimmed.to_string())
}

/// 获取结构化的 Stash 储藏条目详情列表
pub fn stash_list_detailed(repo_path: &str) -> Result<Vec<StashEntry>, GitError> {
    // 使用 Unit Separator (\x1f) 分隔字段，避免消息内容含冒号/管道符引起解析错位
    let output = run_git_cli(
        repo_path,
        &["stash", "list", "--format=%gd%x1f%H%x1f%ct%x1f%gs"],
    )?;
    let mut entries = Vec::new();
    for (idx, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 4 {
            continue;
        }
        let ref_name = parts[0].trim().to_string();
        let sha = parts[1].trim().to_string();
        let timestamp = parts[2].trim().parse::<i64>().unwrap_or(0);
        let (branch, message) = parse_stash_subject(parts[3]);
        entries.push(StashEntry {
            index: idx,
            ref_name,
            sha,
            branch,
            message,
            timestamp,
        });
    }
    Ok(entries)
}

/// 查看指定 Stash 条目包含的变更文件列表（包含工作区修改、暂存区修改及未跟踪文件）
pub fn stash_show_files(repo_path: &str, index: usize) -> Result<Vec<CommitChangedFile>, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let stash_ref = format!("stash@{{{}}}", index);
    let obj = repo.revparse_single(&stash_ref).map_err(|e| {
        GitError::with_details(
            GitErrorCode::CommitNotFound,
            format!("未找到指定的 Stash 条目: {}", stash_ref),
            e.message().to_string(),
        )
    })?;

    let stash_commit = obj.peel_to_commit().map_err(|_| {
        GitError::new(GitErrorCode::CommitNotFound, "目标 Stash 对象不是有效提交")
    })?;

    let stash_tree = stash_commit.tree().map_err(GitError::from)?;
    let base_tree = stash_commit.parents().next().and_then(|p| p.tree().ok());

    let mut diff = repo
        .diff_tree_to_tree(base_tree.as_ref(), Some(&stash_tree), None)
        .map_err(GitError::from)?;
    let mut find_opts = DiffFindOptions::new();
    find_opts.renames(true).copies(true);
    let _ = diff.find_similar(Some(&mut find_opts));

    let files = RefCell::new(Vec::<CommitChangedFile>::new());

    let collect_diff = |d: &git2::Diff<'_>, force_untracked: bool| {
        let _ = d.foreach(
            &mut |delta, _| {
                let status = if force_untracked {
                    FileDeltaStatus::Untracked
                } else {
                    match delta.status() {
                        Delta::Added => FileDeltaStatus::Added,
                        Delta::Deleted => FileDeltaStatus::Deleted,
                        Delta::Modified => FileDeltaStatus::Modified,
                        Delta::Renamed => FileDeltaStatus::Renamed,
                        Delta::Copied => FileDeltaStatus::Copied,
                        _ => FileDeltaStatus::Modified,
                    }
                };
                let path = delta
                    .new_file()
                    .path()
                    .or_else(|| delta.old_file().path())
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let old_path = delta
                    .old_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                let is_binary = delta.flags().contains(git2::DiffFlags::BINARY);
                files.borrow_mut().push(CommitChangedFile {
                    path,
                    old_path,
                    status,
                    additions: 0,
                    deletions: 0,
                    is_binary,
                });
                true
            },
            Some(&mut |_, _| {
                if let Some(last) = files.borrow_mut().last_mut() {
                    last.is_binary = true;
                }
                true
            }),
            None,
            Some(&mut |_, _, line| {
                let mut list = files.borrow_mut();
                if let Some(last) = list.last_mut() {
                    match line.origin() {
                        '+' => last.additions += 1,
                        '-' => last.deletions += 1,
                        _ => {}
                    }
                }
                true
            }),
        );
    };

    collect_diff(&diff, false);

    // 若 Stash 包含第 3 父提交（-u 储藏的未跟踪文件快照），一并展开文件清单
    if let Some(untracked_parent) = stash_commit.parents().nth(2) {
        if let Ok(untracked_tree) = untracked_parent.tree() {
            if let Ok(u_diff) = repo.diff_tree_to_tree(None, Some(&untracked_tree), None) {
                collect_diff(&u_diff, true);
            }
        }
    }

    Ok(files.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::cli_fallback::is_git_cli_available;

    fn git(repo: &str, args: &[&str]) -> String {
        run_git_cli(repo, args).unwrap_or_else(|e| panic!("git {} 应执行成功: {}", args.join(" "), e))
    }

    fn commit_file(repo: &str, name: &str, content: &str, message: &str) {
        std::fs::write(std::path::Path::new(repo).join(name), content).unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-m", message]);
    }

    /// 分叉时 pull --ff-only 必须失败，且工作区与 HEAD 保持原样（无 merge 提交）
    #[test]
    fn pull_ff_only_rejects_diverged_branches_without_touching_worktree() {
        if !is_git_cli_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = sandbox.path().join("remote");
        let work = sandbox.path().join("work");
        std::fs::create_dir_all(&remote).unwrap();
        let remote_str = remote.to_string_lossy().to_string();
        let work_str = work.to_string_lossy().to_string();
        let sandbox_str = sandbox.path().to_string_lossy().to_string();

        git(&remote_str, &["init", "-b", "main"]);
        git(&remote_str, &["config", "user.name", "Test"]);
        git(&remote_str, &["config", "user.email", "t@t.t"]);
        commit_file(&remote_str, "f.txt", "v1", "R1");

        git(&sandbox_str, &["clone", &remote_str, &work_str]);
        git(&work_str, &["config", "user.name", "Test"]);
        git(&work_str, &["config", "user.email", "t@t.t"]);
        commit_file(&work_str, "f.txt", "local", "LOCAL");
        let head_before = git(&work_str, &["rev-parse", "HEAD"]);
        commit_file(&remote_str, "f.txt", "remote", "R2");

        let err = pull(&work_str, None, None).expect_err("分叉时快进拉取必须失败");
        assert!(
            err.message.contains("已分叉"),
            "应返回中文分叉提示，实际: {}",
            err.message
        );

        assert_eq!(git(&work_str, &["rev-parse", "HEAD"]), head_before);
        assert_eq!(
            std::fs::read_to_string(work.join("f.txt")).unwrap(),
            "local"
        );
        assert!(
            !work.join(".git").join("MERGE_HEAD").exists(),
            "不应留下合并中间态"
        );
    }

    /// 远端单纯超前时快进拉取应成功
    #[test]
    fn pull_ff_only_succeeds_when_remote_is_strictly_ahead() {
        if !is_git_cli_available() {
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let remote = sandbox.path().join("remote");
        let work = sandbox.path().join("work");
        std::fs::create_dir_all(&remote).unwrap();
        let remote_str = remote.to_string_lossy().to_string();
        let work_str = work.to_string_lossy().to_string();
        let sandbox_str = sandbox.path().to_string_lossy().to_string();

        git(&remote_str, &["init", "-b", "main"]);
        git(&remote_str, &["config", "user.name", "Test"]);
        git(&remote_str, &["config", "user.email", "t@t.t"]);
        commit_file(&remote_str, "f.txt", "v1", "R1");
        git(&sandbox_str, &["clone", &remote_str, &work_str]);

        commit_file(&remote_str, "f.txt", "v2", "R2");
        pull(&work_str, None, None).expect("纯超前时快进拉取应成功");
        assert_eq!(
            std::fs::read_to_string(work.join("f.txt")).unwrap(),
            "v2"
        );
    }

    #[test]
    fn get_remotes_empty_then_added() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let root = dir.path().to_string_lossy().to_string();

        assert!(get_remotes(&root).unwrap().is_empty());

        repo.remote("origin", "https://example.com/demo.git").unwrap();
        assert_eq!(get_remotes(&root).unwrap(), vec!["origin".to_string()]);
    }

    #[test]
    fn get_remotes_invalid_path_errors() {
        let err = get_remotes("C:/__definitely_not_exist_xyz__").unwrap_err();
        assert_eq!(err.code, GitErrorCode::InvalidGitRepo);
    }

    #[test]
    fn validate_ref_name_blocks_option_injection() {
        assert!(validate_ref_name("-D", "分支名").is_err());
        assert!(validate_ref_name("--orphan", "分支名").is_err());
        assert!(validate_ref_name("a..b", "分支名").is_err());
        assert!(validate_ref_name("feat/my-branch_1", "分支名").is_ok());
    }
}
