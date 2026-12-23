//! 零外部依赖的轻量仓库状态监听器
//! 通过后台低开销线程检测 `.git/HEAD`、`.git/refs`、`.git/packed-refs`、`.git/index` 及工作区元数据指纹，
//! 具备防抖合并、高频目录过滤及瞬时可取消能力，避免 Windows ReadDirectoryChangesW 锁目录句柄问题。

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use git2::Repository;

use crate::git::error::{GitError, GitErrorCode};
use crate::git::types::RepoChangedEvent;

/// 仓库变更事件回调类型（无桌面框架耦合）
pub type RepoChangedCallback = Arc<dyn Fn(RepoChangedEvent) + Send + Sync + 'static>;

/// 忽略的高频构建/依赖目录，防止大项目扫描耗时
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    "__pycache__",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
];

/// 单次工作区扫描最多访问条目数（确保超大仓库仍保持毫秒级响应）
const MAX_WATCH_ENTRIES: usize = 15_000;
/// 轮询间隔（700ms）
const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// 变更防抖合并间隔（300ms）
const DEBOUNCE_SLEEP: Duration = Duration::from_millis(300);

struct ActiveWatcher {
    repo_path: String,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// 全局仓库监听器状态（任意时刻监听当前打开仓库）
#[derive(Default)]
pub struct WatcherState {
    inner: Mutex<Option<ActiveWatcher>>,
}

impl WatcherState {
    /// 启动对指定仓库的监听（若已在监听其他仓库则先安全停掉旧线程）
    pub fn watch(&self, on_change: RepoChangedCallback, repo_path: String) -> Result<(), GitError> {
        let repo = Repository::open(&repo_path).map_err(|e| {
            GitError::with_details(
                GitErrorCode::InvalidGitRepo,
                format!("无法监听非法仓库: {}", repo_path),
                e.message().to_string(),
            )
        })?;

        let git_dir = repo.path().to_path_buf();
        let workdir = repo.workdir().map(Path::to_path_buf);
        let normalized_path = workdir
            .as_deref()
            .unwrap_or(git_dir.as_path())
            .canonicalize()
            .unwrap_or_else(|_| workdir.clone().unwrap_or_else(|| git_dir.clone()))
            .to_string_lossy()
            .replace("\\\\?\\", "")
            .replace('\\', "/");
        drop(repo);

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.as_ref() {
            if existing.repo_path == normalized_path && !existing.stop_flag.load(Ordering::Relaxed)
            {
                return Ok(());
            }
        }

        // 先停止旧监听线程
        if let Some(mut prev) = guard.take() {
            prev.stop_flag.store(true, Ordering::Relaxed);
            if let Some(h) = prev.handle.take() {
                let _ = h.join();
            }
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let emit_repo_path = normalized_path.clone();

        let handle = thread::Builder::new()
            .name("shunt-watcher".to_string())
            .spawn(move || {
                let mut last_refs = fingerprint_refs(&git_dir);
                let mut last_index = fingerprint_file(&git_dir.join("index"));
                let mut last_workdir = workdir
                    .as_deref()
                    .map(fingerprint_workdir)
                    .unwrap_or(0);

                while !stop_clone.load(Ordering::Relaxed) {
                    // 分片休眠，保证切换仓库或退出时 <= 100ms 瞬时响应
                    let mut slept = Duration::ZERO;
                    while slept < POLL_INTERVAL && !stop_clone.load(Ordering::Relaxed) {
                        let step = Duration::from_millis(100);
                        thread::sleep(step);
                        slept += step;
                    }
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }

                    let cur_refs = fingerprint_refs(&git_dir);
                    let cur_index = fingerprint_file(&git_dir.join("index"));
                    let cur_workdir = workdir
                        .as_deref()
                        .map(fingerprint_workdir)
                        .unwrap_or(0);

                    let refs_changed = cur_refs != last_refs;
                    let index_changed = cur_index != last_index;
                    let workdir_changed = cur_workdir != last_workdir;

                    if refs_changed || index_changed || workdir_changed {
                        // 轻量防抖：等待短暂窗口合并突发写盘，避免一次保存触发多次重复刷新
                        thread::sleep(DEBOUNCE_SLEEP);
                        thread::sleep(DEBOUNCE_SLEEP);
                        if stop_clone.load(Ordering::Relaxed) {
                            break;
                        }
                        let final_refs = fingerprint_refs(&git_dir);
                        let final_index = fingerprint_file(&git_dir.join("index"));
                        let final_workdir = workdir
                            .as_deref()
                            .map(fingerprint_workdir)
                            .unwrap_or(0);

                        let r_chg = final_refs != last_refs;
                        let i_chg = final_index != last_index;
                        let w_chg = final_workdir != last_workdir;

                        last_refs = final_refs;
                        last_index = final_index;
                        last_workdir = final_workdir;

                        let changed_count = (r_chg as u8) + (i_chg as u8) + (w_chg as u8);
                        let kind = if changed_count > 1 {
                            "all"
                        } else if r_chg {
                            "refs"
                        } else if i_chg {
                            "index"
                        } else {
                            "workdir"
                        };

                        let timestamp = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);

                        let payload = RepoChangedEvent {
                            repo_path: emit_repo_path.clone(),
                            kind: kind.to_string(),
                            timestamp,
                        };
                        on_change(payload);
                    }
                }
            })
            .map_err(|e| {
                GitError::with_details(
                    GitErrorCode::IoError,
                    "启动仓库文件监听线程失败",
                    e.to_string(),
                )
            })?;

        *guard = Some(ActiveWatcher {
            repo_path: normalized_path,
            stop_flag,
            handle: Some(handle),
        });

        Ok(())
    }

    /// 停止当前仓库监听
    pub fn unwatch(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut prev) = guard.take() {
            prev.stop_flag.store(true, Ordering::Relaxed);
            if let Some(h) = prev.handle.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for WatcherState {
    fn drop(&mut self) {
        self.unwatch();
    }
}

/// 对单个文件的存在性、大小与修改时间哈希
fn hash_file_meta(path: &Path, hasher: &mut DefaultHasher) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        1u8.hash(hasher);
        meta.len().hash(hasher);
        if let Ok(mtime) = meta.modified() {
            if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                dur.as_secs().hash(hasher);
                dur.subsec_nanos().hash(hasher);
            }
        }
    } else {
        0u8.hash(hasher);
    }
}

fn fingerprint_file(path: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_file_meta(path, &mut hasher);
    hasher.finish()
}

/// 计算 `.git` 关键引用与状态文件指纹（HEAD、packed-refs、MERGE/REBASE/CHERRY_PICK/REVERT_HEAD 及 refs/**）
fn fingerprint_refs(git_dir: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    for rel in [
        "HEAD",
        "packed-refs",
        "MERGE_HEAD",
        "REBASE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "ORIG_HEAD",
    ] {
        rel.hash(&mut hasher);
        hash_file_meta(&git_dir.join(rel), &mut hasher);
    }

    // 递归哈希 .git/refs 目录下各分支/标签文件元数据（路径固定轻量）
    let mut stack = vec![git_dir.join("refs")];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            visited += 1;
            if visited > 5000 {
                break;
            }
            if let Ok(meta) = fs::symlink_metadata(&p) {
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    stack.push(p);
                } else {
                    p.to_string_lossy().hash(&mut hasher);
                    hash_file_meta(&p, &mut hasher);
                }
            }
        }
    }

    hasher.finish()
}

/// 计算工作区非忽略文件的轻量元数据指纹（不读文件内容，仅采样路径/大小/mtime）
fn fingerprint_workdir(workdir: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut stack = vec![workdir.to_path_buf()];
    let mut visited = 0usize;

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if IGNORED_DIRS.contains(&name.as_str()) {
                    return None;
                }
                Some((name, e.path()))
            })
            .collect();
        children.sort_by(|a, b| a.0.cmp(&b.0));

        for (name, path) in children {
            visited += 1;
            if visited > MAX_WATCH_ENTRIES {
                break;
            }
            if let Ok(meta) = fs::symlink_metadata(&path) {
                name.hash(&mut hasher);
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    // 目录本身修改时间也计入指纹（捕获增删文件）
                    if let Ok(mtime) = meta.modified() {
                        if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                            dur.as_secs().hash(&mut hasher);
                            dur.subsec_nanos().hash(&mut hasher);
                        }
                    }
                    stack.push(path);
                } else {
                    meta.len().hash(&mut hasher);
                    if let Ok(mtime) = meta.modified() {
                        if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                            dur.as_secs().hash(&mut hasher);
                            dur.subsec_nanos().hash(&mut hasher);
                        }
                    }
                }
            }
        }
    }

    hasher.finish()
}
