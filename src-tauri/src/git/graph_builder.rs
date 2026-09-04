use std::collections::HashMap;
use git2::{Delta, Oid, Repository, Sort};

use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::{
    CommitChangedFile, CommitDetail, CommitGraphConnection, CommitHistoryPage, CommitNode,
    FileDeltaStatus, GitCommitRef,
};

/// 提取历史提交图谱列表（支持拓扑排序与车道连线计算）
pub fn get_commit_history(
    repo_path: &str,
    limit: usize,
    offset: usize,
) -> Result<CommitHistoryPage, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    if repo.is_empty().unwrap_or(false) {
        return Ok(CommitHistoryPage {
            commits: Vec::new(),
            total: 0,
            offset,
            limit,
            has_more: false,
        });
    }

    // 1. 构建 OID 到 Ref 徽章的映射
    let mut ref_map: HashMap<Oid, Vec<GitCommitRef>> = HashMap::new();

    // 收集 HEAD
    if let Some(target) = repo
        .head()
        .ok()
        .and_then(|h| h.target().or_else(|| h.peel_to_commit().ok().map(|c| c.id())))
    {
        ref_map.entry(target).or_default().push(GitCommitRef {
            name: "HEAD".to_string(),
            is_head: true,
            is_remote: false,
            is_tag: false,
        });
    }

    // 收集所有引用（本地分支、远程分支、标签）
    if let Ok(references) = repo.references() {
        for r_res in references.flatten() {
            if let Some(target) = r_res.target().or_else(|| r_res.peel_to_commit().ok().map(|c| c.id())) {
                let shorthand = r_res.shorthand().unwrap_or("").to_string();
                if shorthand.is_empty() || shorthand == "HEAD" {
                    continue;
                }
                let is_remote = r_res.is_remote();
                let is_tag = r_res.is_tag();

                ref_map.entry(target).or_default().push(GitCommitRef {
                    name: shorthand,
                    is_head: false,
                    is_remote,
                    is_tag,
                });
            }
        }
    }

    // 2. 配置 Revwalk 拓扑排序与时间排序
    let mut revwalk = repo.revwalk().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "初始化 Revwalk 失败",
            e.message().to_string(),
        )
    })?;

    revwalk
        .set_sorting(Sort::TOPOLOGICAL | Sort::TIME)
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "设置排序规则失败",
                e.message().to_string(),
            )
        })?;

    // 推送 HEAD 以及所有分支和标签
    let _ = revwalk.push_glob("refs/heads/*");
    let _ = revwalk.push_glob("refs/tags/*");
    let _ = revwalk.push_head();

    let all_oids: Vec<Oid> = revwalk.flatten().collect();
    let total = all_oids.len();

    if total == 0 {
        return Ok(CommitHistoryPage {
            commits: Vec::new(),
            total: 0,
            offset,
            limit,
            has_more: false,
        });
    }

    // 3. 执行单遍流式确定性车道分配与连线路由算法 (Lane Compaction)
    let end_idx = total.min(offset.saturating_add(limit));
    let mut active_lanes: Vec<Option<Oid>> = Vec::new();
    let mut commit_nodes: Vec<CommitNode> = Vec::new();

    for (idx, &oid) in all_oids.iter().enumerate() {
        // 遍历所有 OID 直到当前分页结束，确保前面所有节点的车道状态一致
        if idx >= end_idx && commit_nodes.len() >= limit {
            break;
        }

        let commit = match repo.find_commit(oid) {
            Ok(c) => c,
            Err(_) => continue,
        };

        // A. 为当前提交定轨
        let mut my_lane = None;
        for (lane_idx, slot) in active_lanes.iter().enumerate() {
            if *slot == Some(oid) {
                my_lane = Some(lane_idx);
                break;
            }
        }

        let lane = match my_lane {
            Some(l) => l,
            None => {
                // 寻找第一个空槽复用 (Compaction)
                let empty_slot = active_lanes.iter().position(|s| s.is_none());
                match empty_slot {
                    Some(l) => {
                        active_lanes[l] = Some(oid);
                        l
                    }
                    None => {
                        let l = active_lanes.len();
                        active_lanes.push(Some(oid));
                        l
                    }
                }
            }
        };

        // B. 处理父提交与车道连线
        let parents: Vec<Oid> = commit.parents().map(|p| p.id()).collect();
        let mut connections = Vec::new();

        if parents.is_empty() {
            // 根提交：终结当前车道
            active_lanes[lane] = None;
        } else {
            // 处理首个父提交（主干延续）
            let p0 = parents[0];
            let existing_lane_for_p0 = active_lanes.iter().position(|s| *s == Some(p0));

            let p0_lane = match existing_lane_for_p0 {
                Some(existing) => {
                    // 已有其他车道指向 p0，当前车道在此汇合并释放
                    active_lanes[lane] = None;
                    existing
                }
                None => {
                    // 当前车道继续指向 p0
                    active_lanes[lane] = Some(p0);
                    lane
                }
            };

            connections.push(CommitGraphConnection {
                parent_sha: p0.to_string(),
                from_lane: lane,
                to_lane: p0_lane,
            });

            // 处理次父提交（合并分支来源）
            for &p_other in &parents[1..] {
                let existing_other_lane = active_lanes.iter().position(|s| *s == Some(p_other));
                let other_lane = match existing_other_lane {
                    Some(existing) => existing,
                    None => {
                        // 分配新车道给次父提交
                        let empty_slot = active_lanes.iter().position(|s| s.is_none());
                        match empty_slot {
                            Some(slot) => {
                                active_lanes[slot] = Some(p_other);
                                slot
                            }
                            None => {
                                let slot = active_lanes.len();
                                active_lanes.push(Some(p_other));
                                slot
                            }
                        }
                    }
                };

                connections.push(CommitGraphConnection {
                    parent_sha: p_other.to_string(),
                    from_lane: lane,
                    to_lane: other_lane,
                });
            }
        }

        // C. 若当前索引落在分页区间内，构造 CommitNode
        if idx >= offset && idx < end_idx {
            let sha = oid.to_string();
            let short_sha = sha.chars().take(7).collect();
            let raw_msg = commit.message().unwrap_or("");
            let summary = raw_msg.lines().next().unwrap_or("").to_string();
            let author = commit.author();
            let author_name = author.name().unwrap_or("Unknown").to_string();
            let author_email = author.email().unwrap_or("").to_string();
            let timestamp = commit.time().seconds();
            let parent_shas = parents.iter().map(|p| p.to_string()).collect();
            let refs = ref_map.remove(&oid).unwrap_or_default();

            commit_nodes.push(CommitNode {
                sha,
                short_sha,
                summary,
                message: raw_msg.to_string(),
                author_name,
                author_email,
                timestamp,
                parent_shas,
                lane,
                connections,
                refs,
            });
        }
    }

    let has_more = end_idx < total;

    Ok(CommitHistoryPage {
        commits: commit_nodes,
        total,
        offset,
        limit,
        has_more,
    })
}

/// 提取指定提交的详细信息与文件改动统计
pub fn get_commit_details(repo_path: &str, commit_sha: &str) -> Result<CommitDetail, GitError> {
    let repo = Repository::open(repo_path).map_err(|e| {
        GitError::with_details(
            GitErrorCode::InvalidGitRepo,
            format!("打开仓库失败: {}", repo_path),
            e.message().to_string(),
        )
    })?;

    let obj = repo.revparse_single(commit_sha).map_err(|e| {
        GitError::with_details(
            GitErrorCode::CommitNotFound,
            format!("未找到指定的提交: {}", commit_sha),
            e.message().to_string(),
        )
    })?;

    let commit = obj.as_commit().ok_or_else(|| {
        GitError::new(GitErrorCode::CommitNotFound, "目标对象不是 Commit 类型")
    })?;

    let sha = commit.id().to_string();
    let short_sha = sha.chars().take(7).collect();
    let author = commit.author();
    let committer = commit.committer();
    let author_name = author.name().unwrap_or("Unknown").to_string();
    let author_email = author.email().unwrap_or("").to_string();
    let committer_name = committer.name().unwrap_or("Unknown").to_string();
    let committer_email = committer.email().unwrap_or("").to_string();
    let timestamp = commit.time().seconds();
    let message = commit.message().unwrap_or("").to_string();
    let parent_shas: Vec<String> = commit.parents().map(|p| p.id().to_string()).collect();

    // 计算与父提交的 Diff
    let commit_tree = commit.tree().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "获取 Commit 树对象失败",
            e.message().to_string(),
        )
    })?;

    let parent_tree = commit.parents().next().and_then(|p| p.tree().ok());
    let diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), None)
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "计算提交差异失败",
                e.message().to_string(),
            )
        })?;

    let stats = diff.stats().ok();
    let total_additions = stats.as_ref().map(|s| s.insertions()).unwrap_or(0);
    let total_deletions = stats.as_ref().map(|s| s.deletions()).unwrap_or(0);

    let mut changed_files = Vec::new();
    for (delta_idx, delta) in diff.deltas().enumerate() {
        let status = match delta.status() {
            Delta::Added => FileDeltaStatus::Added,
            Delta::Deleted => FileDeltaStatus::Deleted,
            Delta::Modified => FileDeltaStatus::Modified,
            Delta::Renamed => FileDeltaStatus::Renamed,
            Delta::Copied => FileDeltaStatus::Copied,
            Delta::Untracked => FileDeltaStatus::Untracked,
            Delta::Conflicted => FileDeltaStatus::Conflicted,
            _ => FileDeltaStatus::Modified,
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

        // 尝试从 patch 提取单文件行统计
        let (additions, deletions) = if let Ok(Some(patch)) = git2::Patch::from_diff(&diff, delta_idx) {
            let mut adds = 0;
            let mut dels = 0;
            for h_idx in 0..patch.num_hunks() {
                if let Ok((_, l_count)) = patch.hunk(h_idx) {
                    for l_idx in 0..l_count {
                        if let Ok(line) = patch.line_in_hunk(h_idx, l_idx) {
                            match line.origin() {
                                '+' => adds += 1,
                                '-' => dels += 1,
                                _ => {}
                            }
                        }
                    }
                }
            }
            (adds, dels)
        } else {
            (0, 0)
        };

        changed_files.push(CommitChangedFile {
            path,
            old_path,
            status,
            additions,
            deletions,
        });
    }

    Ok(CommitDetail {
        sha,
        short_sha,
        author_name,
        author_email,
        committer_name,
        committer_email,
        timestamp,
        message,
        parent_shas,
        changed_files,
        total_additions,
        total_deletions,
    })
}
