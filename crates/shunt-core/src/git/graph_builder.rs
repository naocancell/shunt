use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};
use git2::{Delta, DiffFindOptions, DiffOptions, Oid, Repository, Sort};

use crate::git::error::{GitError, GitErrorCode};
use crate::git::path_utils::validate_relative_path;
use crate::git::types::{
    CommitChangedFile, CommitDetail, CommitGraphConnection, CommitHistoryPage, CommitNode,
    FileDeltaStatus, GitCommitRef,
};

/// 车道快照检查点步长：每 200 个提交保存一次 active_lanes，实现 O(limit) 高速分页
const CHECKPOINT_INTERVAL: usize = 200;
/// 图谱缓存最大保留槽位数（防止多仓切换无限增长内存）
const MAX_GRAPH_CACHE_ENTRIES: usize = 12;

/// 图谱查询选项
#[derive(Debug, Clone, Default, Hash, PartialEq, Eq)]
pub struct CommitHistoryQuery {
    pub branch: Option<String>,
    pub include_remotes: bool,
    pub search: Option<String>,
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
struct GraphCacheKey {
    repo_key: String,
    branch: Option<String>,
    include_remotes: bool,
    search: Option<String>,
    file_path: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedGraph {
    refs_fingerprint: u64,
    oids: Vec<Oid>,
    /// checkpoints[k] 记录执行到 idx = k * CHECKPOINT_INTERVAL 之前的 active_lanes 快照
    checkpoints: Vec<Vec<Option<Oid>>>,
}

static GRAPH_CACHE: OnceLock<Mutex<HashMap<GraphCacheKey, CachedGraph>>> = OnceLock::new();

fn graph_cache() -> &'static Mutex<HashMap<GraphCacheKey, CachedGraph>> {
    GRAPH_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 计算仓库 refs（含 HEAD、分支、远端分支、标签）的确定性指纹，用于缓存一致性校验
fn compute_refs_fingerprint_and_map(
    repo: &Repository,
    include_remotes: bool,
) -> (u64, HashMap<Oid, Vec<GitCommitRef>>) {
    let mut ref_map: HashMap<Oid, Vec<GitCommitRef>> = HashMap::new();
    let mut fingerprint_items: Vec<(String, Oid)> = Vec::new();

    // 1. 收集 HEAD（优先剥离到 Commit OID）
    if let Some(target) = repo
        .head()
        .ok()
        .and_then(|h| h.peel_to_commit().ok().map(|c| c.id()).or_else(|| h.target()))
    {
        fingerprint_items.push(("HEAD".to_string(), target));
        ref_map.entry(target).or_default().push(GitCommitRef {
            name: "HEAD".to_string(),
            is_head: true,
            is_remote: false,
            is_tag: false,
        });
    }

    // 2. 收集全部本地分支、远程分支与标签（修复 P1-3：附注标签必须 peel_to_commit）
    if let Ok(references) = repo.references() {
        for r_res in references.flatten() {
            let full_name = r_res.name().unwrap_or("").to_string();
            let shorthand = r_res.shorthand().unwrap_or("").to_string();
            if shorthand.is_empty() || shorthand == "HEAD" || full_name.ends_with("/HEAD") {
                continue;
            }
            let is_remote = r_res.is_remote();
            if is_remote && !include_remotes {
                continue;
            }
            let is_tag = r_res.is_tag();

            // 附注标签（git tag -a）的 target() 是 Tag Object OID，必须优先 peel_to_commit()
            let commit_oid = match r_res.peel_to_commit() {
                Ok(commit) => Some(commit.id()),
                Err(_) => {
                    // 仅对非 Tag 引用尝试直接 target 兜底（指向 blob/tree 的特殊 tag 直接忽略）
                    if is_tag {
                        None
                    } else {
                        r_res.target()
                    }
                }
            };

            if let Some(target) = commit_oid {
                fingerprint_items.push((full_name, target));
                ref_map.entry(target).or_default().push(GitCommitRef {
                    name: shorthand,
                    is_head: false,
                    is_remote,
                    is_tag,
                });
            }
        }
    }

    fingerprint_items.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = DefaultHasher::new();
    fingerprint_items.hash(&mut hasher);
    (hasher.finish(), ref_map)
}

/// 推进单个提交节点的车道状态并计算其连线路由
fn step_lane(
    active_lanes: &mut Vec<Option<Oid>>,
    oid: Oid,
    parents: &[Oid],
) -> (usize, Vec<CommitGraphConnection>) {
    let my_lane = active_lanes.iter().position(|slot| *slot == Some(oid));
    let lane = match my_lane {
        Some(l) => l,
        None => match active_lanes.iter().position(|s| s.is_none()) {
            Some(l) => {
                active_lanes[l] = Some(oid);
                l
            }
            None => {
                let l = active_lanes.len();
                active_lanes.push(Some(oid));
                l
            }
        },
    };

    let mut connections = Vec::with_capacity(parents.len());
    if parents.is_empty() {
        active_lanes[lane] = None;
    } else {
        let p0 = parents[0];
        let p0_lane = match active_lanes.iter().position(|s| *s == Some(p0)) {
            Some(existing) => {
                active_lanes[lane] = None;
                existing
            }
            None => {
                active_lanes[lane] = Some(p0);
                lane
            }
        };

        connections.push(CommitGraphConnection {
            parent_sha: p0.to_string(),
            from_lane: lane,
            to_lane: p0_lane,
        });

        for &p_other in &parents[1..] {
            let other_lane = match active_lanes.iter().position(|s| *s == Some(p_other)) {
                Some(existing) => existing,
                None => match active_lanes.iter().position(|s| s.is_none()) {
                    Some(slot) => {
                        active_lanes[slot] = Some(p_other);
                        slot
                    }
                    None => {
                        let slot = active_lanes.len();
                        active_lanes.push(Some(p_other));
                        slot
                    }
                },
            };

            connections.push(CommitGraphConnection {
                parent_sha: p_other.to_string(),
                from_lane: lane,
                to_lane: other_lane,
            });
        }
    }

    (lane, connections)
}

/// 判断提交是否触碰指定文件路径（对比其第一父提交或空树）
fn commit_touches_file(repo: &Repository, commit: &git2::Commit<'_>, clean_file_path: &str) -> bool {
    let Ok(commit_tree) = commit.tree() else {
        return false;
    };
    let parent_tree = commit.parents().next().and_then(|p| p.tree().ok());
    let mut opts = DiffOptions::new();
    opts.pathspec(clean_file_path).disable_pathspec_match(true);
    repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), Some(&mut opts))
        .map(|d| d.deltas().len() > 0)
        .unwrap_or(false)
}

/// 提取历史提交图谱列表（兼容原有 3 参数签名，默认包含本地+远端全部分支与标签）
pub fn get_commit_history(
    repo_path: &str,
    limit: usize,
    offset: usize,
) -> Result<CommitHistoryPage, GitError> {
    get_commit_history_with_options(
        repo_path,
        limit,
        offset,
        &CommitHistoryQuery {
            branch: None,
            include_remotes: true,
            search: None,
            file_path: None,
        },
    )
}

/// 提取历史提交图谱列表（支持分支筛选、远端开关、后端关键词搜索、路径历史与高性能分页缓存）
pub fn get_commit_history_with_options(
    repo_path: &str,
    limit: usize,
    offset: usize,
    query: &CommitHistoryQuery,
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

    // 规范化查询条件
    let clean_branch = query
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let clean_search = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let clean_file_path = match query.file_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(fp) => Some(validate_relative_path(fp)?),
        None => None,
    };

    let (refs_fingerprint, mut ref_map) =
        compute_refs_fingerprint_and_map(&repo, query.include_remotes);

    let repo_key = repo
        .path()
        .canonicalize()
        .unwrap_or_else(|_| repo.path().to_path_buf())
        .to_string_lossy()
        .to_string();

    let cache_key = GraphCacheKey {
        repo_key,
        branch: clean_branch.clone(),
        include_remotes: query.include_remotes,
        search: clean_search.clone(),
        file_path: clean_file_path.clone(),
    };

    // 尝试命中图谱分页缓存
    let mut cached_entry = {
        let guard = graph_cache().lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(&cache_key)
            .filter(|c| c.refs_fingerprint == refs_fingerprint)
            .cloned()
    };

    // 缓存未命中时构建排好序的 OID 列表
    if cached_entry.is_none() {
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

        if let Some(ref br) = clean_branch {
            // 按指定分支名过滤（优先匹配本地/远端/完整 refspec）
            let resolved_oid = repo
                .find_reference(&format!("refs/heads/{}", br))
                .or_else(|_| repo.find_reference(&format!("refs/remotes/{}", br)))
                .or_else(|_| repo.find_reference(br))
                .ok()
                .and_then(|r| r.peel_to_commit().ok().map(|c| c.id()))
                .or_else(|| {
                    repo.revparse_single(br)
                        .ok()
                        .and_then(|o| o.peel_to_commit().ok().map(|c| c.id()))
                });

            match resolved_oid {
                Some(oid) => {
                    let _ = revwalk.push(oid);
                }
                None => {
                    return Err(GitError::new(
                        GitErrorCode::BranchNotFound,
                        format!("未找到指定的分支或引用: {}", br),
                    ));
                }
            }
        } else {
            // 全图模式：推入本地分支、标签、HEAD 以及远端分支（若开启 include_remotes）
            let _ = revwalk.push_glob("refs/heads/*");
            let _ = revwalk.push_glob("refs/tags/*");
            if query.include_remotes {
                let _ = revwalk.push_glob("refs/remotes/*");
            }
            let _ = revwalk.push_head();
        }

        let mut oids: Vec<Oid> = Vec::new();
        for oid in revwalk.flatten() {
            if clean_search.is_none() && clean_file_path.is_none() {
                oids.push(oid);
                continue;
            }
            let Ok(commit) = repo.find_commit(oid) else {
                continue;
            };
            if let Some(ref kw) = clean_search {
                let sha_lower = oid.to_string();
                let msg_lower = commit.message().unwrap_or("").to_lowercase();
                let author = commit.author();
                let name_lower = author.name().unwrap_or("").to_lowercase();
                let email_lower = author.email().unwrap_or("").to_lowercase();
                let matched = sha_lower.starts_with(kw)
                    || msg_lower.contains(kw)
                    || name_lower.contains(kw)
                    || email_lower.contains(kw);
                if !matched {
                    continue;
                }
            }
            if let Some(ref fp) = clean_file_path {
                if !commit_touches_file(&repo, &commit, fp) {
                    continue;
                }
            }
            oids.push(oid);
        }

        cached_entry = Some(CachedGraph {
            refs_fingerprint,
            oids,
            checkpoints: vec![Vec::new()],
        });
    }

    let mut entry = cached_entry.unwrap();
    let total = entry.oids.len();

    if total == 0 || offset >= total {
        return Ok(CommitHistoryPage {
            commits: Vec::new(),
            total,
            offset,
            limit,
            has_more: false,
        });
    }

    let end_idx = total.min(offset.saturating_add(limit));

    // 从距离 offset 最近且已算过的 checkpoint 恢复 active_lanes，避免从 0 重算
    let target_cp = offset / CHECKPOINT_INTERVAL;
    let start_cp = target_cp.min(entry.checkpoints.len().saturating_sub(1));
    let start_idx = start_cp * CHECKPOINT_INTERVAL;
    let mut active_lanes = entry.checkpoints[start_cp].clone();
    let mut commit_nodes = Vec::with_capacity(end_idx.saturating_sub(offset));

    for idx in start_idx..end_idx {
        // 沿途记录新检查点，使后续翻页直接跳跃
        if idx > 0 && idx % CHECKPOINT_INTERVAL == 0 {
            let cp_slot = idx / CHECKPOINT_INTERVAL;
            if cp_slot == entry.checkpoints.len() {
                entry.checkpoints.push(active_lanes.clone());
            }
        }

        let oid = entry.oids[idx];
        let commit = match repo.find_commit(oid) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let parents: Vec<Oid> = commit.parents().map(|p| p.id()).collect();
        let (lane, connections) = step_lane(&mut active_lanes, oid, &parents);

        if idx >= offset {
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

    // 在 end_idx 处正好落在检查点边界时也落盘快照
    if end_idx > 0 && end_idx % CHECKPOINT_INTERVAL == 0 {
        let cp_slot = end_idx / CHECKPOINT_INTERVAL;
        if cp_slot == entry.checkpoints.len() {
            entry.checkpoints.push(active_lanes);
        }
    }

    // 回写更新后的检查点缓存
    {
        let mut guard = graph_cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_GRAPH_CACHE_ENTRIES && !guard.contains_key(&cache_key) {
            guard.clear();
        }
        guard.insert(cache_key, entry);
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

/// 提取指定提交的详细信息与文件改动统计（兼容原有 2 参数签名，默认对比第一父提交）
pub fn get_commit_details(repo_path: &str, commit_sha: &str) -> Result<CommitDetail, GitError> {
    get_commit_details_with_options(repo_path, commit_sha, None)
}

/// 提取指定提交的详细信息与文件改动统计（O(n) 单遍 diff.foreach + 重命名识别 + 多父切换）
pub fn get_commit_details_with_options(
    repo_path: &str,
    commit_sha: &str,
    parent_index: Option<usize>,
) -> Result<CommitDetail, GitError> {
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

    let commit = obj.peel_to_commit().map_err(|_| {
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
    let is_merge = parent_shas.len() > 1;

    let commit_tree = commit.tree().map_err(|e| {
        GitError::with_details(
            GitErrorCode::Git2Error,
            "获取 Commit 树对象失败",
            e.message().to_string(),
        )
    })?;

    let p_idx = parent_index.unwrap_or(0);
    let selected_parent = commit
        .parents()
        .nth(p_idx)
        .or_else(|| commit.parents().next());
    let compared_parent_sha = selected_parent.as_ref().map(|p| p.id().to_string());
    let parent_tree = selected_parent.and_then(|p| p.tree().ok());

    let mut diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), None)
        .map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "计算提交差异失败",
                e.message().to_string(),
            )
        })?;

    // 开启重命名/拷贝检测，正确还原 Rename / Copy 状态
    let mut find_opts = DiffFindOptions::new();
    find_opts.renames(true).copies(true);
    let _ = diff.find_similar(Some(&mut find_opts));

    // 单遍 O(总行数) 流式扫描统计每个文件的增删行数与二进制标记，彻底消除 O(n²) Patch::from_diff
    struct ScanState {
        files: Vec<CommitChangedFile>,
        total_additions: usize,
        total_deletions: usize,
    }

    let state = RefCell::new(ScanState {
        files: Vec::new(),
        total_additions: 0,
        total_deletions: 0,
    });

    let _ = diff.foreach(
        &mut |delta, _progress| {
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

            let is_binary = delta.flags().contains(git2::DiffFlags::BINARY);

            state.borrow_mut().files.push(CommitChangedFile {
                path,
                old_path,
                status,
                additions: 0,
                deletions: 0,
                is_binary,
            });
            true
        },
        Some(&mut |_delta, _binary| {
            if let Some(last) = state.borrow_mut().files.last_mut() {
                last.is_binary = true;
            }
            true
        }),
        None,
        Some(&mut |_delta, _hunk, line| {
            let mut st = state.borrow_mut();
            match line.origin() {
                '+' => {
                    st.total_additions += 1;
                    if let Some(last) = st.files.last_mut() {
                        last.additions += 1;
                    }
                }
                '-' => {
                    st.total_deletions += 1;
                    if let Some(last) = st.files.last_mut() {
                        last.deletions += 1;
                    }
                }
                _ => {}
            }
            true
        }),
    );

    let final_state = state.into_inner();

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
        changed_files: final_state.files,
        total_additions: final_state.total_additions,
        total_deletions: final_state.total_deletions,
        is_merge,
        compared_parent_sha,
    })
}
