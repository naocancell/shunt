//! Shunt 全局状态机与异步后端桥接层
//!
//! 负责统一管理多仓库工作区、分支/标签/储藏、工作区与暂存区状态、
//! Diff 与冲突内容、提交图谱分页/过滤/搜索、6 个竞态防护序号、
//! 仓库文件监听（350ms 防抖）、窗口聚焦静默刷新（1500ms 节流）以及 UI 持久化偏好。
//!
//! 所有 `shunt_core` 同步调用均在 `cx.background_executor().spawn(...)` 中执行，
//! 严禁阻塞 GPUI UI 渲染线程；同时直接调用 `shunt_core::git::*` 同步引擎函数，
//! 不依赖 Tokio Reactor，避免 `spawn_blocking` 在无 Runtime 上下文中 panic。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AsyncApp, Context, Task, WeakEntity};
use shunt_core::git::{
    conflict, diff_generator,
    error::{GitError, GitErrorCode},
    graph_builder::{self, CommitHistoryQuery},
    operations, remote_and_branch, repo_manager, staging_engine, status_tracker,
    types::{
        BranchList, CommitChangedFile, CommitDetail, CommitNode, ConflictFileContent,
        ConflictStrategy, FileDeltaStatus, FileDiff, FileStatusItem, OperationResult,
        RepoChangedEvent, RepoSignature, RepoState, RepoStatus, RepositoryInfo, ResetMode,
        StashEntry, TagItem,
    },
    watcher::WatcherState,
    workspace,
};
use tokio::sync::mpsc;

use crate::persistence::{DiffViewMode, FileViewMode, UiState};
use crate::theme::AppThemeMode;

/// 仓库历史列表持久化上限
const MAX_RECENT_REPOS: usize = 100;
/// 提交图谱默认每页条数
pub const DEFAULT_COMMITS_PAGE_SIZE: usize = 100;
/// 提交图谱触底加载默认增量条数
pub const DEFAULT_COMMITS_MORE_BATCH_SIZE: usize = 200;
/// 工作区扫描默认下钻深度
pub const DEFAULT_SCAN_MAX_DEPTH: u8 = 3;
/// 前端消费文件监听事件的防抖窗口（毫秒）
const WATCH_DEBOUNCE_DURATION: Duration = Duration::from_millis(350);
/// 窗口重新聚焦触发静默刷新的节流间隔（毫秒）
const FOCUS_REFRESH_THROTTLE: Duration = Duration::from_millis(1500);

// ============================================================================
// 导出辅助类型
// ============================================================================

/// 工作台主视图切换枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveView {
    /// 更改视图（工作区文件状态、提交箱、Diff / 冲突解决）
    #[default]
    Changes,
    /// 历史视图（提交图谱、分支/搜索过滤、提交详情与历史文件 Diff）
    History,
}

/// 远程同步动作种类（用于区分工具栏加载态与按钮禁用）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    Fetch,
    Pull,
    Push,
}

/// 通知级别
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Info,
    Warning,
    Error,
}

/// 待根壳消费的通知消息（可投递至 `window.push_notification` 或内联提示）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub message: String,
}

impl Notice {
    pub fn new(kind: NoticeKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Success, message)
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Info, message)
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Warning, message)
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(NoticeKind::Error, message)
    }
}

/// 当前选中文件引用（保存完整状态元数据与暂存区归属）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedFileRef {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileDeltaStatus,
    pub is_staged: bool,
}

impl SelectedFileRef {
    pub fn is_conflicted(&self) -> bool {
        self.status == FileDeltaStatus::Conflicted
    }

    pub fn to_status_item(&self) -> FileStatusItem {
        FileStatusItem {
            path: self.path.clone(),
            old_path: self.old_path.clone(),
            status: self.status,
            is_staged: self.is_staged,
        }
    }
}

impl From<FileStatusItem> for SelectedFileRef {
    fn from(item: FileStatusItem) -> Self {
        Self {
            path: item.path,
            old_path: item.old_path,
            status: item.status,
            is_staged: item.is_staged,
        }
    }
}

impl From<&FileStatusItem> for SelectedFileRef {
    fn from(item: &FileStatusItem) -> Self {
        Self {
            path: item.path.clone(),
            old_path: item.old_path.clone(),
            status: item.status,
            is_staged: item.is_staged,
        }
    }
}

/// 一键提交并推送执行结果（推送失败时仍保留 `committed: true`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickCommitPushResult {
    pub committed: bool,
    pub pushed: bool,
}

/// 提交历史加载覆写参数（未指定字段沿用当前图谱过滤状态）
#[derive(Debug, Clone, Default)]
pub struct LoadCommitsOptions {
    pub append: Option<bool>,
    pub branch: Option<Option<String>>,
    pub search: Option<Option<String>>,
    pub include_remotes: Option<bool>,
}

/// 提交历史查询内部快照（避免在异步任务中重复读取实体）
struct ResolvedCommitQuery {
    limit: usize,
    offset: usize,
    append: bool,
    branch: Option<String>,
    search: Option<String>,
    include_remotes: bool,
}

// ============================================================================
// 纯工具辅助函数
// ============================================================================

/// 规范化路径分隔符与 Windows 前缀，便于比较用户输入路径与后端 canonical 路径
fn normalize_path_key(raw: &str) -> String {
    let mut normalized = raw.trim().replace("\\\\?\\", "").replace('\\', "/");
    // 保留根路径 "/" 或盘符根 "C:/" 外，去除尾部多余斜杠
    while normalized.len() > 1 && normalized.ends_with('/') {
        let bytes = normalized.as_bytes();
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'/' {
            break;
        }
        normalized.pop();
    }
    #[cfg(windows)]
    {
        normalized = normalized.to_ascii_lowercase();
    }
    normalized
}

fn paths_equal(a: &str, b: &str) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn normalize_opt_str(input: Option<String>) -> Option<String> {
    input
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 将指定仓库置顶去重并截断至最多 100 条
fn upsert_repo(list: &[RepositoryInfo], info: RepositoryInfo) -> Vec<RepositoryInfo> {
    let mut next = Vec::with_capacity(list.len().min(MAX_RECENT_REPOS) + 1);
    let key = normalize_path_key(&info.path);
    next.push(info);
    for item in list {
        if normalize_path_key(&item.path) != key {
            next.push(item.clone());
            if next.len() >= MAX_RECENT_REPOS {
                break;
            }
        }
    }
    next
}

/// 合并并按路径去重仓库清单（新扫描结果优先保留）
fn merge_dedup_repos(found: Vec<RepositoryInfo>, existing: &[RepositoryInfo]) -> Vec<RepositoryInfo> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity((found.len() + existing.len()).min(MAX_RECENT_REPOS));
    for repo in found.into_iter().chain(existing.iter().cloned()) {
        let key = normalize_path_key(&repo.path);
        if seen.insert(key) {
            out.push(repo);
            if out.len() >= MAX_RECENT_REPOS {
                break;
            }
        }
    }
    out
}

/// 对分支清单进行稳定排序（当前分支置顶，其余按小写字母序与原名排序）
fn sort_branch_list(branches: &mut BranchList) {
    let current = branches.current_branch.clone();
    branches.local_branches.sort_by(|a, b| {
        let a_cur = current.as_deref() == Some(a.as_str());
        let b_cur = current.as_deref() == Some(b.as_str());
        b_cur
            .cmp(&a_cur)
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
            .then_with(|| a.cmp(b))
    });
    branches.local_branch_items.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    branches.remote_branches.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
}

/// 选取首个可用变动文件（优先级：冲突 > 已暂存 > 未暂存 > 未跟踪）
pub fn pick_first_available_file(status: &RepoStatus) -> Option<SelectedFileRef> {
    status
        .conflicted
        .first()
        .or_else(|| status.staged.first())
        .or_else(|| status.unstaged.first())
        .or_else(|| status.untracked.first())
        .map(SelectedFileRef::from)
}

/// 在最新状态中定位同名文件：优先冲突区与目标暂存区，若已跨区转移则回退另一区
pub fn find_matching_status_file(
    status: &RepoStatus,
    target: &SelectedFileRef,
    prefer_staged: Option<bool>,
) -> Option<SelectedFileRef> {
    if target.status == FileDeltaStatus::Conflicted {
        if let Some(item) = status.conflicted.iter().find(|f| f.path == target.path) {
            return Some(SelectedFileRef::from(item));
        }
    }

    let want_staged = prefer_staged.unwrap_or(target.is_staged);
    if want_staged {
        if let Some(item) = status.staged.iter().find(|f| f.path == target.path) {
            return Some(SelectedFileRef::from(item));
        }
        status
            .unstaged
            .iter()
            .chain(status.untracked.iter())
            .chain(status.conflicted.iter())
            .find(|f| f.path == target.path)
            .map(SelectedFileRef::from)
    } else {
        if let Some(item) = status
            .unstaged
            .iter()
            .chain(status.untracked.iter())
            .find(|f| f.path == target.path)
        {
            return Some(SelectedFileRef::from(item));
        }
        status
            .staged
            .iter()
            .chain(status.conflicted.iter())
            .find(|f| f.path == target.path)
            .map(SelectedFileRef::from)
    }
}

/// 仅用于 `stash_list` 兜底接口：把原始字符串行转为最小 `StashEntry`
fn parse_fallback_stash_entries(lines: Vec<String>) -> Vec<StashEntry> {
    lines
        .into_iter()
        .enumerate()
        .map(|(index, line)| {
            let trimmed = line.trim().to_string();
            let (ref_name, message) = match trimmed.split_once(':') {
                Some((r, m)) if r.starts_with("stash@{") => {
                    (r.trim().to_string(), m.trim().to_string())
                }
                _ => (format!("stash@{{{index}}}"), trimmed),
            };
            StashEntry {
                index,
                ref_name,
                sha: String::new(),
                branch: String::new(),
                message,
                timestamp: 0,
            }
        })
        .collect()
}

/// 根据新状态计算后续应选中的文件并异步刷新其 Diff
fn reselect_after_status_change(
    state: &mut GitAppState,
    status: &RepoStatus,
    prefer_staged: Option<bool>,
    cx: &mut Context<GitAppState>,
) {
    if let Some(current) = state.selected_file.clone() {
        let next = find_matching_status_file(status, &current, prefer_staged)
            .or_else(|| pick_first_available_file(status));
        state.select_file(next, false, cx);
    }
}

// ============================================================================
// 全局状态实体定义
// ============================================================================

/// Shunt 全局响应式状态实体（以 `gpui::Entity<GitAppState>` 被全应用共享订阅）
pub struct GitAppState {
    // --- 视图与持久化偏好 ---
    pub active_view: ActiveView,
    pub theme: AppThemeMode,
    pub file_view_mode: FileViewMode,
    pub diff_view_mode: DiffViewMode,
    pub sidebar_collapsed: bool,
    pub split_sidebar: f32,
    pub split_scm: f32,
    pub split_graph_detail: Option<f32>,
    pub split_commit_detail: f32,
    pub repositories: Vec<RepositoryInfo>,
    pub workspace_root: Option<String>,

    // --- 当前仓库与数据 ---
    pub repo_path: Option<String>,
    pub repo_info: Option<RepositoryInfo>,
    pub branches: Option<BranchList>,
    pub current_branch: Option<String>,
    pub signature: Option<RepoSignature>,
    pub remotes: Vec<String>,
    pub status: Option<RepoStatus>,
    pub selected_file: Option<SelectedFileRef>,
    pub file_diff: Option<FileDiff>,
    pub conflict_content: Option<ConflictFileContent>,
    pub diff_ignore_whitespace: bool,
    pub diff_word_wrap: bool,

    // --- 提交作者编辑状态（避免切分支/刷新覆盖用户输入） ---
    pub author_name: String,
    pub author_email: String,
    pub identity_touched: bool,

    // --- 提交图谱与历史详情 ---
    pub commits: Vec<CommitNode>,
    pub commits_total: usize,
    pub commits_has_more: bool,
    pub graph_branch_filter: Option<String>,
    pub graph_search_query: String,
    pub graph_include_remotes: bool,
    pub selected_commit: Option<CommitNode>,
    pub commit_detail: Option<CommitDetail>,
    pub commit_parent_index: Option<usize>,
    pub selected_commit_file_path: Option<String>,
    pub commit_file_diff: Option<FileDiff>,

    // --- 标签与储藏 ---
    pub tags: Vec<TagItem>,
    pub stashes: Vec<StashEntry>,
    pub stash_files_map: HashMap<usize, Vec<CommitChangedFile>>,
    pub stash_files_loading: HashSet<usize>,

    // --- 加载态、错误、通知与监听 ---
    pub loading: bool,
    pub diff_loading: bool,
    pub conflict_loading: bool,
    pub commits_loading: bool,
    pub commits_loading_more: bool,
    pub commit_detail_loading: bool,
    pub commit_file_diff_loading: bool,
    pub scanning: bool,
    pub sync_loading: bool,
    pub sync_action: Option<SyncAction>,
    pub error: Option<GitError>,
    pub pending_notices: VecDeque<Notice>,
    pub watcher_active: bool,
    pub last_focus_refresh: Option<Instant>,

    // --- 6 个竞态防护序号 ---
    open_repo_seq: u64,
    file_diff_seq: u64,
    commit_history_seq: u64,
    commit_detail_seq: u64,
    commit_file_diff_seq: u64,
    conflict_seq: u64,

    // --- 内部文件监听通道与任务句柄 ---
    watcher: Arc<WatcherState>,
    watch_tx: Option<mpsc::UnboundedSender<RepoChangedEvent>>,
    watch_task: Option<Task<()>>,
    watch_debounce_task: Option<Task<()>>,
    pending_watch_kinds: HashSet<String>,
}

impl Drop for GitAppState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl GitAppState {
    /// 构造全局状态实体并从本地配置加载持久化 `UiState`
    ///
    /// 若存在最近打开的仓库，请由根视图在窗口初始化后调用 `bootstrap_initial_repo(cx)`。
    pub fn new(_cx: &mut Context<Self>) -> Self {
        let mut ui = UiState::load();
        ui.sanitize();

        Self {
            active_view: ActiveView::Changes,
            theme: ui.theme,
            file_view_mode: ui.file_view_mode,
            diff_view_mode: ui.diff_view_mode,
            sidebar_collapsed: ui.sidebar_collapsed,
            split_sidebar: ui.split_sidebar,
            split_scm: ui.split_scm,
            split_graph_detail: ui.split_graph_detail,
            split_commit_detail: ui.split_commit_detail,
            repositories: ui.repositories,
            workspace_root: ui.workspace_root,

            repo_path: None,
            repo_info: None,
            branches: None,
            current_branch: None,
            signature: None,
            remotes: Vec::new(),
            status: None,
            selected_file: None,
            file_diff: None,
            conflict_content: None,
            diff_ignore_whitespace: false,
            diff_word_wrap: false,

            author_name: String::new(),
            author_email: String::new(),
            identity_touched: false,

            commits: Vec::new(),
            commits_total: 0,
            commits_has_more: false,
            graph_branch_filter: None,
            graph_search_query: String::new(),
            graph_include_remotes: true,
            selected_commit: None,
            commit_detail: None,
            commit_parent_index: None,
            selected_commit_file_path: None,
            commit_file_diff: None,

            tags: Vec::new(),
            stashes: Vec::new(),
            stash_files_map: HashMap::new(),
            stash_files_loading: HashSet::new(),

            loading: false,
            diff_loading: false,
            conflict_loading: false,
            commits_loading: false,
            commits_loading_more: false,
            commit_detail_loading: false,
            commit_file_diff_loading: false,
            scanning: false,
            sync_loading: false,
            sync_action: None,
            error: None,
            pending_notices: VecDeque::new(),
            watcher_active: false,
            last_focus_refresh: None,

            open_repo_seq: 0,
            file_diff_seq: 0,
            commit_history_seq: 0,
            commit_detail_seq: 0,
            commit_file_diff_seq: 0,
            conflict_seq: 0,

            watcher: Arc::new(WatcherState::default()),
            watch_tx: None,
            watch_task: None,
            watch_debounce_task: None,
            pending_watch_kinds: HashSet::new(),
        }
    }

    /// 若持久化列表存在最近仓库且当前未打开仓库，则自动打开 `repositories[0]`
    pub fn bootstrap_initial_repo(&mut self, cx: &mut Context<Self>) {
        if self.repo_path.is_some() {
            return;
        }
        if let Some(first_path) = self.repositories.first().map(|r| r.path.clone()) {
            self.open_repo(first_path, cx);
        }
    }

    /// 导出当前持久化 UI 状态并安全落盘
    fn to_ui_state(&self) -> UiState {
        UiState {
            repositories: self.repositories.clone(),
            workspace_root: self.workspace_root.clone(),
            theme: self.theme,
            file_view_mode: self.file_view_mode,
            diff_view_mode: self.diff_view_mode,
            sidebar_collapsed: self.sidebar_collapsed,
            split_sidebar: self.split_sidebar,
            split_scm: self.split_scm,
            split_graph_detail: self.split_graph_detail,
            split_commit_detail: self.split_commit_detail,
        }
    }

    fn persist_ui_state(&self) {
        let mut ui = self.to_ui_state();
        ui.sanitize();
        ui.save();
    }

    /// 清空当前仓库全部数据并作废所有在途异步请求序号
    fn clear_repo_data(&mut self) {
        self.open_repo_seq = self.open_repo_seq.wrapping_add(1);
        self.file_diff_seq = self.file_diff_seq.wrapping_add(1);
        self.commit_history_seq = self.commit_history_seq.wrapping_add(1);
        self.commit_detail_seq = self.commit_detail_seq.wrapping_add(1);
        self.commit_file_diff_seq = self.commit_file_diff_seq.wrapping_add(1);
        self.conflict_seq = self.conflict_seq.wrapping_add(1);

        self.repo_path = None;
        self.repo_info = None;
        self.branches = None;
        self.current_branch = None;
        self.signature = None;
        self.remotes.clear();
        self.status = None;
        self.selected_file = None;
        self.file_diff = None;
        self.conflict_content = None;
        self.author_name.clear();
        self.author_email.clear();
        self.identity_touched = false;

        self.commits.clear();
        self.commits_total = 0;
        self.commits_has_more = false;
        self.graph_branch_filter = None;
        self.graph_search_query.clear();
        self.selected_commit = None;
        self.commit_detail = None;
        self.commit_parent_index = None;
        self.selected_commit_file_path = None;
        self.commit_file_diff = None;

        self.tags.clear();
        self.stashes.clear();
        self.stash_files_map.clear();
        self.stash_files_loading.clear();

        self.loading = false;
        self.diff_loading = false;
        self.conflict_loading = false;
        self.commits_loading = false;
        self.commits_loading_more = false;
        self.commit_detail_loading = false;
        self.commit_file_diff_loading = false;
        self.sync_loading = false;
        self.sync_action = None;
        self.error = None;
    }

    /// 将指定提交结果即时回写 `repo_info.head_commit_sha` 与仓库历史缓存
    fn apply_new_commit_head(&mut self, new_commit: &CommitNode) {
        if let Some(mut info) = self.repo_info.clone() {
            info.head_commit_sha = Some(new_commit.sha.clone());
            info.is_empty = false;
            info.repo_state = RepoState::Clean;
            let updated_repos = upsert_repo(&self.repositories, info.clone());
            self.repo_info = Some(info);
            self.repositories = updated_repos;
            self.persist_ui_state();
        }
    }

    // ========================================================================
    // 通知、错误与纯 UI 偏好动作
    // ========================================================================

    pub fn push_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.pending_notices.push_back(notice);
        cx.notify();
    }

    pub fn show_notice(&mut self, kind: NoticeKind, message: impl Into<String>, cx: &mut Context<Self>) {
        self.push_notice(Notice::new(kind, message), cx);
    }

    /// 取出并清空所有待消费通知（供根壳在 `observe` / `render` 中推给 Notification）
    pub fn drain_notices(&mut self) -> Vec<Notice> {
        self.pending_notices.drain(..).collect()
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        if self.error.take().is_some() {
            cx.notify();
        }
    }

    pub fn set_active_view(&mut self, view: ActiveView, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.active_view = view;
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: AppThemeMode, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            self.persist_ui_state();
            cx.notify();
        }
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = match self.theme {
            AppThemeMode::Dark => AppThemeMode::Light,
            AppThemeMode::Light => AppThemeMode::Dark,
        };
        self.set_theme(next, cx);
    }

    pub fn set_file_view_mode(&mut self, mode: FileViewMode, cx: &mut Context<Self>) {
        if self.file_view_mode != mode {
            self.file_view_mode = mode;
            self.persist_ui_state();
            cx.notify();
        }
    }

    pub fn set_diff_view_mode(&mut self, mode: DiffViewMode, cx: &mut Context<Self>) {
        if self.diff_view_mode != mode {
            self.diff_view_mode = mode;
            self.persist_ui_state();
            cx.notify();
        }
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.sidebar_collapsed != collapsed {
            self.sidebar_collapsed = collapsed;
            self.persist_ui_state();
            cx.notify();
        }
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.set_sidebar_collapsed(!self.sidebar_collapsed, cx);
    }

    pub fn set_split_sidebar(&mut self, width: f32, cx: &mut Context<Self>) {
        self.split_sidebar = width;
        self.persist_ui_state();
        cx.notify();
    }

    pub fn set_split_scm(&mut self, width: f32, cx: &mut Context<Self>) {
        self.split_scm = width;
        self.persist_ui_state();
        cx.notify();
    }

    pub fn set_split_graph_detail(&mut self, height: Option<f32>, cx: &mut Context<Self>) {
        self.split_graph_detail = height;
        self.persist_ui_state();
        cx.notify();
    }

    pub fn set_split_commit_detail(&mut self, width: f32, cx: &mut Context<Self>) {
        self.split_commit_detail = width;
        self.persist_ui_state();
        cx.notify();
    }

    pub fn set_diff_ignore_whitespace(&mut self, ignore: bool, cx: &mut Context<Self>) {
        if self.diff_ignore_whitespace == ignore {
            return;
        }
        self.diff_ignore_whitespace = ignore;
        let sel_file = self.selected_file.clone();
        let sel_commit_file = self.selected_commit_file_path.clone();
        if sel_file.is_some() {
            self.select_file(sel_file, false, cx);
        }
        if sel_commit_file.is_some() {
            self.select_commit_file(sel_commit_file, false, cx);
        }
        cx.notify();
    }

    pub fn set_diff_word_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        if self.diff_word_wrap != wrap {
            self.diff_word_wrap = wrap;
            cx.notify();
        }
    }

    pub fn set_author_name(&mut self, name: String, cx: &mut Context<Self>) {
        self.author_name = name;
        self.identity_touched = true;
        cx.notify();
    }

    pub fn set_author_email(&mut self, email: String, cx: &mut Context<Self>) {
        self.author_email = email;
        self.identity_touched = true;
        cx.notify();
    }

    /// 重置提交作者身份为仓库默认配置（后端命令 #6: `get_signature`）
    pub fn reset_author_identity(&mut self, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let sig = cx
                .background_executor()
                .spawn(async move { repo_manager::get_signature(&p) })
                .await
                .unwrap_or(RepoSignature {
                    name: None,
                    email: None,
                });
            let _ = this.update(cx, |s, cx| {
                if s.repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    s.author_name = sig.name.clone().unwrap_or_default();
                    s.author_email = sig.email.clone().unwrap_or_default();
                    s.signature = Some(sig);
                    s.identity_touched = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ========================================================================
    // 文件监听循环、窗口聚焦节流与优雅退出
    // ========================================================================

    /// 启动文件监听消息消费循环（350ms 防抖聚合，跳过在途重操作）
    pub fn start_watching_loop(&mut self, cx: &mut Context<Self>) {
        if self.watch_task.is_some() && self.watch_tx.is_some() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<RepoChangedEvent>();
        self.watch_tx = Some(tx);

        let task = cx.spawn(async move |this, cx| {
            while let Some(evt) = rx.recv().await {
                let Ok(()) = this.update(cx, |s, cx| {
                    let Some(cur_path) = s.repo_path.as_deref() else {
                        return;
                    };
                    if !paths_equal(cur_path, &evt.repo_path) {
                        return;
                    }
                    s.pending_watch_kinds.insert(evt.kind);

                    // 替换旧定时器实现严格 350ms 防抖（drop 旧 Task 即自动取消）
                    s.watch_debounce_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(WATCH_DEBOUNCE_DURATION)
                            .await;

                        let trigger = this.update(cx, |s, _cx| {
                            s.watch_debounce_task = None;
                            let kinds: HashSet<String> = s.pending_watch_kinds.drain().collect();
                            if s.loading || s.sync_loading || s.repo_path.is_none() {
                                return None;
                            }
                            let refresh_refs = kinds.contains("refs") || kinds.contains("all");
                            let commits_limit = s.commits.len().max(DEFAULT_COMMITS_PAGE_SIZE);
                            Some((refresh_refs, commits_limit))
                        });

                        let Ok(Some((refresh_refs, commits_limit))) = trigger else {
                            return;
                        };

                        if refresh_refs {
                            let status_this = this.clone();
                            let commits_this = this.clone();
                            let tags_this = this.clone();
                            let stashes_this = this.clone();

                            let t_status = cx.spawn(async move |sub_cx| {
                                do_refresh_status(status_this, sub_cx, true).await;
                            });
                            let t_commits = cx.spawn(async move |sub_cx| {
                                do_load_commits(
                                    commits_this,
                                    sub_cx,
                                    commits_limit,
                                    0,
                                    LoadCommitsOptions::default(),
                                )
                                .await;
                            });
                            let t_tags = cx.spawn(async move |sub_cx| {
                                do_load_tags(tags_this, sub_cx).await;
                            });
                            let t_stashes = cx.spawn(async move |sub_cx| {
                                do_load_stashes(stashes_this, sub_cx).await;
                            });
                            t_status.await;
                            t_commits.await;
                            t_tags.await;
                            t_stashes.await;
                        } else {
                            do_refresh_status(this.clone(), cx, true).await;
                        }
                    }));
                }) else {
                    break;
                };
            }
        });

        self.watch_task = Some(task);
    }

    /// 开始监听指定仓库（后端命令 #2: `watch_repository`）
    pub fn start_watching_repo(&mut self, repo_path: String, cx: &mut Context<Self>) {
        if repo_path.trim().is_empty() {
            return;
        }
        self.start_watching_loop(cx);
        let Some(tx) = self.watch_tx.clone() else {
            return;
        };
        let watcher = Arc::clone(&self.watcher);
        let expected_seq = self.open_repo_seq;
        let path_for_bg = repo_path.clone();

        cx.spawn(async move |this, cx| {
            let still_current = this
                .read_with(cx, |s, _app| s.open_repo_seq == expected_seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let watcher_for_bg = Arc::clone(&watcher);
            let watch_res = cx
                .background_executor()
                .spawn(async move {
                    let cb = Arc::new(move |ev: RepoChangedEvent| {
                        let _ = tx.send(ev);
                    });
                    watcher_for_bg.watch(cb, path_for_bg)
                })
                .await;

            let still_active = this
                .update(cx, |s, cx| {
                    if s.open_repo_seq == expected_seq {
                        s.watcher_active = watch_res.is_ok();
                        cx.notify();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);

            // 若后台启动监听期间已被新仓库抢占或停止监听，立即清理残留监听线程
            if !still_active && watch_res.is_ok() {
                cx.background_executor()
                    .spawn(async move {
                        watcher.unwatch();
                    })
                    .detach();
            }
        })
        .detach();
    }

    /// 停止仓库文件监听（后端命令 #3: `unwatch_repository`）
    pub fn stop_watching_repo(&mut self, cx: &mut Context<Self>) {
        self.watch_debounce_task = None;
        self.pending_watch_kinds.clear();
        self.watcher_active = false;
        let watcher = Arc::clone(&self.watcher);
        cx.background_executor()
            .spawn(async move {
                watcher.unwatch();
            })
            .detach();
        cx.notify();
    }

    /// 窗口重新聚焦时的节流静默刷新（1500ms 节流）
    pub fn on_window_focus(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(last) = self.last_focus_refresh {
            if now.duration_since(last) < FOCUS_REFRESH_THROTTLE {
                return;
            }
        }
        if self.repo_path.is_none()
            || self.repo_info.is_none()
            || self.loading
            || self.sync_loading
        {
            return;
        }
        self.last_focus_refresh = Some(now);
        self.refresh_status(true, cx);
    }

    /// 停止文件监听并释放全部后台接收与防抖任务句柄（应用退出或析构时调用）
    pub fn shutdown(&mut self) {
        self.watch_debounce_task = None;
        self.watch_task = None;
        self.watch_tx = None;
        self.pending_watch_kinds.clear();
        self.watcher.unwatch();
        self.watcher_active = false;
    }

    // ========================================================================
    // 仓库生命周期与工作区管理
    // ========================================================================

    /// 打开指定仓库并级联加载分支、状态、身份、远端、提交历史、标签与储藏
    /// （后端命令 #4/#5/#6/#7/#33/#19/#37/#45/#2）
    pub fn open_repo(&mut self, raw_path: String, cx: &mut Context<Self>) {
        let trimmed = raw_path.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let _ = do_open_repo(this, cx, trimmed, true).await;
        })
        .detach();
    }

    /// 添加并打开仓库（等价 `open_repo`）
    pub fn add_repository(&mut self, path: String, cx: &mut Context<Self>) {
        self.open_repo(path, cx);
    }

    /// 从管理列表移除仓库（不删除磁盘文件）；删空时停止监听并回到空态页
    pub fn remove_repository(&mut self, path: String, cx: &mut Context<Self>) {
        let target_key = normalize_path_key(&path);
        self.repositories
            .retain(|r| normalize_path_key(&r.path) != target_key);
        self.persist_ui_state();

        let removing_current = self
            .repo_path
            .as_deref()
            .is_some_and(|cur| normalize_path_key(cur) == target_key);

        if removing_current {
            if let Some(next_repo) = self.repositories.first().map(|r| r.path.clone()) {
                self.open_repo(next_repo, cx);
            } else {
                self.stop_watching_repo(cx);
                self.clear_repo_data();
            }
        }
        cx.notify();
    }

    /// 扫描工作区根目录下的所有 Git 仓库（后端命令 #1: `scan_repositories`）
    pub fn scan_workspace(
        &mut self,
        root_path: Option<String>,
        max_depth: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let root = normalize_opt_str(root_path).or_else(|| self.workspace_root.clone());
        let Some(root) = root else {
            return;
        };
        let depth = Some(max_depth.unwrap_or(DEFAULT_SCAN_MAX_DEPTH));
        self.scanning = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let root_bg = root.clone();
            let res = cx
                .background_executor()
                .spawn(async move { workspace::scan_repositories(&root_bg, depth) })
                .await;

            let mut auto_open_path = None;
            let _ = this.update(cx, |s, cx| {
                s.scanning = false;
                match res {
                    Ok(found) => {
                        let dedup = merge_dedup_repos(found, &s.repositories);
                        if s.repo_info.is_none() {
                            auto_open_path = dedup.first().map(|r| r.path.clone());
                        }
                        s.repositories = dedup;
                        s.workspace_root = Some(root.clone());
                        s.persist_ui_state();
                    }
                    Err(err) => {
                        s.error = Some(err);
                    }
                }
                cx.notify();
            });

            if let Some(path) = auto_open_path {
                let _ = do_open_repo(this, cx, path, true).await;
            }
        })
        .detach();
    }

    /// 刷新当前仓库状态、分支、元数据与当前选中文件 Diff（后端命令 #7/#5/#4）
    pub fn refresh_status(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.repo_path.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            do_refresh_status(this, cx, silent).await;
        })
        .detach();
    }

    /// 查询仓库远端名称列表（后端命令 #33: `get_remotes`）
    pub fn load_remotes(&mut self, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::get_remotes(&p) })
                .await;
            if let Ok(remotes) = res {
                let _ = this.update(cx, |s, cx| {
                    if s.repo_path
                        .as_deref()
                        .is_some_and(|cur| paths_equal(cur, &repo_path))
                    {
                        s.remotes = remotes;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    // ========================================================================
    // 暂存、取消暂存、丢弃与 Hunk 精细操作
    // ========================================================================

    /// 暂存指定文件/目录列表（后端命令 #8: `stage_files`）
    pub fn stage_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::stage_files(&p, &paths) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, Some(true), cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 暂存全部变动（后端命令 #9: `stage_all`）
    pub fn stage_all(&mut self, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::stage_all(&p) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, Some(true), cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 取消暂存指定文件/目录列表（后端命令 #10: `unstage_files`）
    pub fn unstage_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::unstage_files(&p, &paths) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, Some(false), cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 取消暂存全部变动（后端命令 #11: `unstage_all`）
    pub fn unstage_all(&mut self, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::unstage_all(&p) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, Some(false), cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 丢弃指定工作区变动或未跟踪文件（后端命令 #12: `discard_changes`）
    pub fn discard_changes(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::discard_changes(&p, &paths) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, None, cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hunk 级暂存（后端命令 #13: `stage_hunk`）
    pub fn stage_hunk(&mut self, file_path: String, patch: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::stage_hunk(&p, &file_path, &patch) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, None, cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hunk 级取消暂存（后端命令 #14: `unstage_hunk`）
    pub fn unstage_hunk(&mut self, file_path: String, patch: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::unstage_hunk(&p, &file_path, &patch) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, None, cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hunk 级丢弃工作区变更（后端命令 #15: `discard_hunk`）
    pub fn discard_hunk(&mut self, file_path: String, patch: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { staging_engine::discard_hunk(&p, &file_path, &patch) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    return;
                }
                match res {
                    Ok(status) => {
                        s.status = Some(status.clone());
                        reselect_after_status_change(s, &status, None, cx);
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ========================================================================
    // 冲突解决与操作中止
    // ========================================================================

    /// 读取冲突文件四路内容（后端命令 #21: `get_conflict_content`，受 `conflict_seq` 保护）
    pub fn load_conflict_content(&mut self, file_path: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.conflict_seq = self.conflict_seq.wrapping_add(1);
        let req_id = self.conflict_seq;
        self.conflict_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { conflict::get_conflict_content(&p, &file_path) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.conflict_seq != req_id {
                    return;
                }
                s.conflict_loading = false;
                match res {
                    Ok(content) => s.conflict_content = Some(content),
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 解决指定文件冲突并自动暂存（后端命令 #22: `resolve_conflict`）
    pub fn resolve_conflict(
        &mut self,
        file_path: String,
        strategy: ConflictStrategy,
        custom_content: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let fp = file_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    conflict::resolve_conflict(&p, &fp, strategy, custom_content.as_deref())
                })
                .await;

            let ok = this
                .update(cx, |s, cx| match res {
                    Ok(status) => {
                        s.status = Some(status);
                        s.conflict_content = None;
                        s.pending_notices.push_back(Notice::success(format!(
                            "已解决冲突并暂存：{file_path}"
                        )));
                        cx.notify();
                        true
                    }
                    Err(err) => {
                        s.error = Some(err);
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);

            if ok {
                do_refresh_status(this.clone(), cx, true).await;
            }
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// 中止当前 Merge / Rebase / Cherry-pick / Revert 操作（后端命令 #23: `abort_operation`）
    pub fn abort_operation(&mut self, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { conflict::abort_operation(&p) })
                .await;

            let ok = this
                .update(cx, |s, cx| match res {
                    Ok(status) => {
                        s.status = Some(status);
                        s.conflict_content = None;
                        s.pending_notices.push_back(Notice::info(
                            "已中止当前合并/变基操作并还原工作区",
                        ));
                        cx.notify();
                        true
                    }
                    Err(err) => {
                        s.error = Some(err);
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);

            if ok {
                do_refresh_status(this.clone(), cx, true).await;
                do_load_commits(
                    this.clone(),
                    cx,
                    DEFAULT_COMMITS_PAGE_SIZE,
                    0,
                    LoadCommitsOptions::default(),
                )
                .await;
            }
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    // ========================================================================
    // 提交与一键提交推送
    // ========================================================================

    /// 创建原子提交（后端命令 #18: `commit_with_options`，含完整前置校验与 HEAD 即时同步）
    pub fn create_commit(
        &mut self,
        message: String,
        author_name: Option<String>,
        author_email: Option<String>,
        amend: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if status.has_conflicts {
            self.error = Some(GitError::new(
                GitErrorCode::MergeConflict,
                "当前存在尚未解决的合并冲突，请先解决全部冲突后再提交",
            ));
            cx.notify();
            return;
        }
        if !amend && status.staged.is_empty() {
            self.error = Some(GitError::new(
                GitErrorCode::EmptyIndex,
                "暂存区暂无变动，无法创建空提交",
            ));
            cx.notify();
            return;
        }
        if message.trim().is_empty() {
            self.error = Some(GitError::new(
                GitErrorCode::EmptyCommitMessage,
                "提交说明不能为空",
            ));
            cx.notify();
            return;
        }

        let clean_name = normalize_opt_str(author_name);
        let clean_email = normalize_opt_str(author_email);
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    staging_engine::commit_with_options(
                        &p,
                        &message,
                        clean_name.as_deref(),
                        clean_email.as_deref(),
                        amend,
                    )
                })
                .await;

            let ok = this
                .update(cx, |s, cx| match res {
                    Ok(new_commit) => {
                        s.apply_new_commit_head(&new_commit);
                        cx.notify();
                        true
                    }
                    Err(err) => {
                        s.error = Some(err);
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);

            if ok {
                let status_this = this.clone();
                let commits_this = this.clone();
                let t_status = cx.spawn(async move |sub_cx| {
                    do_refresh_status(status_this, sub_cx, true).await;
                });
                let t_commits = cx.spawn(async move |sub_cx| {
                    do_load_commits(
                        commits_this,
                        sub_cx,
                        DEFAULT_COMMITS_PAGE_SIZE,
                        0,
                        LoadCommitsOptions::default(),
                    )
                    .await;
                });
                t_status.await;
                t_commits.await;
            }

            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// 一键暂存全部 → 提交 → 检查远端 → 可选推送（后端命令 #9/#18/#33/#34）
    ///
    /// 注意：调用方必须 `.await` 或 `.detach()` 返回的 `Task`，
    /// 推送失败时 `error` 会保留提交成功前缀且返回 `QuickCommitPushResult { committed: true, pushed: false }`。
    #[must_use = "请 await 或 detach 返回的 Task，否则一键提交推送不会执行"]
    pub fn quick_commit_and_push(
        &mut self,
        message: String,
        author_name: Option<String>,
        author_email: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<QuickCommitPushResult> {
        let Some(repo_path) = self.repo_path.clone() else {
            return Task::ready(QuickCommitPushResult {
                committed: false,
                pushed: false,
            });
        };
        let Some(status) = self.status.as_ref() else {
            return Task::ready(QuickCommitPushResult {
                committed: false,
                pushed: false,
            });
        };
        if status.has_conflicts {
            self.error = Some(GitError::new(
                GitErrorCode::MergeConflict,
                "当前存在未解决的合并冲突，已中止一键提交",
            ));
            cx.notify();
            return Task::ready(QuickCommitPushResult {
                committed: false,
                pushed: false,
            });
        }
        if message.trim().is_empty() {
            self.error = Some(GitError::new(
                GitErrorCode::EmptyCommitMessage,
                "提交说明不能为空",
            ));
            cx.notify();
            return Task::ready(QuickCommitPushResult {
                committed: false,
                pushed: false,
            });
        }
        let has_changes = !status.staged.is_empty()
            || !status.unstaged.is_empty()
            || !status.untracked.is_empty();
        if !has_changes {
            self.error = Some(GitError::new(
                GitErrorCode::EmptyIndex,
                "工作区没有可提交的变动，无需提交",
            ));
            cx.notify();
            return Task::ready(QuickCommitPushResult {
                committed: false,
                pushed: false,
            });
        }

        let clean_name = normalize_opt_str(author_name);
        let clean_email = normalize_opt_str(author_email);
        self.loading = true;
        self.sync_loading = true;
        self.sync_action = Some(SyncAction::Push);
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let mut result = QuickCommitPushResult {
                committed: false,
                pushed: false,
            };

            // 1. 暂存全部
            let p_stage = repo_path.clone();
            let stage_res = cx
                .background_executor()
                .spawn(async move { staging_engine::stage_all(&p_stage) })
                .await;

            let staged_ok = this
                .update(cx, |s, cx| match stage_res {
                    Ok(staged) => {
                        let empty = staged.staged.is_empty();
                        s.status = Some(staged);
                        if empty {
                            s.error = Some(GitError::new(
                                GitErrorCode::EmptyIndex,
                                "暂存后仍无可提交内容（可能仅剩忽略文件），已终止",
                            ));
                            cx.notify();
                            false
                        } else {
                            cx.notify();
                            true
                        }
                    }
                    Err(err) => {
                        s.error = Some(err);
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);

            if !staged_ok {
                let _ = this.update(cx, |s, cx| {
                    s.loading = false;
                    s.sync_loading = false;
                    s.sync_action = None;
                    cx.notify();
                });
                return result;
            }

            // 2. 提交
            let p_commit = repo_path.clone();
            let commit_res = cx
                .background_executor()
                .spawn(async move {
                    staging_engine::commit_with_options(
                        &p_commit,
                        &message,
                        clean_name.as_deref(),
                        clean_email.as_deref(),
                        false,
                    )
                })
                .await;

            let committed_ok = this
                .update(cx, |s, cx| match commit_res {
                    Ok(new_commit) => {
                        s.apply_new_commit_head(&new_commit);
                        cx.notify();
                        true
                    }
                    Err(err) => {
                        s.error = Some(err);
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);

            if !committed_ok {
                let _ = this.update(cx, |s, cx| {
                    s.loading = false;
                    s.sync_loading = false;
                    s.sync_action = None;
                    cx.notify();
                });
                return result;
            }
            result.committed = true;

            // 提交后先刷新状态与历史（并行）
            {
                let status_this = this.clone();
                let commits_this = this.clone();
                let t_status = cx.spawn(async move |sub_cx| {
                    do_refresh_status(status_this, sub_cx, true).await;
                });
                let t_commits = cx.spawn(async move |sub_cx| {
                    do_load_commits(
                        commits_this,
                        sub_cx,
                        DEFAULT_COMMITS_PAGE_SIZE,
                        0,
                        LoadCommitsOptions::default(),
                    )
                    .await;
                });
                t_status.await;
                t_commits.await;
            }

            // 3. 检查远端列表
            let p_remotes = repo_path.clone();
            let remotes_res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::get_remotes(&p_remotes) })
                .await;

            let remotes = match remotes_res {
                Ok(list) => {
                    let _ = this.update(cx, |s, cx| {
                        s.remotes = list.clone();
                        cx.notify();
                    });
                    list
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(GitError {
                            code: err.code,
                            message: format!("提交成功，但读取远端配置失败：{}", err.message),
                            details: err.details,
                        });
                        s.loading = false;
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                    return result;
                }
            };

            if remotes.is_empty() {
                let _ = this.update(cx, |s, cx| {
                    s.pending_notices.push_back(Notice::info(
                        "提交成功，未检测到关联的远程仓库，已跳过推送",
                    ));
                    s.loading = false;
                    s.sync_loading = false;
                    s.sync_action = None;
                    cx.notify();
                });
                return result;
            }

            // 4. 推送至远端
            let p_push = repo_path.clone();
            let push_res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::push(&p_push, None, None, false) })
                .await;

            match push_res {
                Ok(_) => {
                    result.pushed = true;
                    let status_this = this.clone();
                    let commits_this = this.clone();
                    let t_commits = cx.spawn(async move |sub_cx| {
                        do_load_commits(
                            commits_this,
                            sub_cx,
                            DEFAULT_COMMITS_PAGE_SIZE,
                            0,
                            LoadCommitsOptions::default(),
                        )
                        .await;
                    });
                    let t_status = cx.spawn(async move |sub_cx| {
                        do_refresh_status(status_this, sub_cx, true).await;
                    });
                    t_commits.await;
                    t_status.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success("一键提交并推送成功"));
                        s.loading = false;
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
                Err(push_err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(GitError {
                            code: push_err.code,
                            message: format!("提交成功，但推送失败：{}", push_err.message),
                            details: push_err.details,
                        });
                        s.loading = false;
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
            }

            result
        })
    }

    // ========================================================================
    // 文件选中、Diff 与提交图谱查询
    // ========================================================================

    /// 选中工作区/暂存区/冲突文件并拉取 Diff（后端命令 #16，受 `file_diff_seq` 保护）
    pub fn select_file(
        &mut self,
        file: Option<SelectedFileRef>,
        force_full: bool,
        cx: &mut Context<Self>,
    ) {
        self.selected_file = file.clone();
        let Some(file) = file else {
            self.file_diff_seq = self.file_diff_seq.wrapping_add(1);
            self.conflict_seq = self.conflict_seq.wrapping_add(1);
            self.file_diff = None;
            self.diff_loading = false;
            self.conflict_content = None;
            self.conflict_loading = false;
            cx.notify();
            return;
        };

        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };

        // 冲突文件自动拉取四路冲突内容，否则清空冲突状态并作废在途请求
        if file.is_conflicted() {
            self.load_conflict_content(file.path.clone(), cx);
        } else {
            self.conflict_seq = self.conflict_seq.wrapping_add(1);
            self.conflict_content = None;
            self.conflict_loading = false;
        }

        self.file_diff_seq = self.file_diff_seq.wrapping_add(1);
        let req_id = self.file_diff_seq;
        let ignore_ws = self.diff_ignore_whitespace;
        self.diff_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    diff_generator::get_file_diff_with_options(
                        &repo_path,
                        &file.path,
                        file.is_staged,
                        ignore_ws,
                        force_full,
                    )
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.file_diff_seq != req_id {
                    return;
                }
                s.diff_loading = false;
                match res {
                    Ok(diff) => s.file_diff = Some(diff),
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 分页加载提交历史与拓扑图谱（后端命令 #19，受 `commit_history_seq` 保护）
    pub fn load_commits(
        &mut self,
        limit: usize,
        offset: usize,
        options: LoadCommitsOptions,
        cx: &mut Context<Self>,
    ) {
        if self.repo_path.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            do_load_commits(this, cx, limit, offset, options).await;
        })
        .detach();
    }

    /// 触底增量加载更多历史提交
    pub fn load_more_commits(&mut self, batch_size: usize, cx: &mut Context<Self>) {
        if !self.commits_has_more || self.commits_loading_more || self.commits_loading {
            return;
        }
        let offset = self.commits.len();
        let limit = if batch_size == 0 {
            DEFAULT_COMMITS_MORE_BATCH_SIZE
        } else {
            batch_size
        };
        self.load_commits(
            limit,
            offset,
            LoadCommitsOptions {
                append: Some(true),
                ..Default::default()
            },
            cx,
        );
    }

    pub fn set_graph_branch_filter(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        let normalized = normalize_opt_str(branch);
        self.graph_branch_filter = normalized.clone();
        self.load_commits(
            DEFAULT_COMMITS_PAGE_SIZE,
            0,
            LoadCommitsOptions {
                append: Some(false),
                branch: Some(normalized),
                ..Default::default()
            },
            cx,
        );
        cx.notify();
    }

    pub fn set_graph_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.graph_search_query = query.clone();
        self.load_commits(
            DEFAULT_COMMITS_PAGE_SIZE,
            0,
            LoadCommitsOptions {
                append: Some(false),
                search: Some(normalize_opt_str(Some(query))),
                ..Default::default()
            },
            cx,
        );
        cx.notify();
    }

    pub fn set_graph_include_remotes(&mut self, include: bool, cx: &mut Context<Self>) {
        self.graph_include_remotes = include;
        self.load_commits(
            DEFAULT_COMMITS_PAGE_SIZE,
            0,
            LoadCommitsOptions {
                append: Some(false),
                include_remotes: Some(include),
                ..Default::default()
            },
            cx,
        );
        cx.notify();
    }

    /// 选中提交并加载详情（后端命令 #20，受 `commit_detail_seq` 保护）
    pub fn select_commit(
        &mut self,
        commit: Option<CommitNode>,
        parent_index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.selected_commit = commit.clone();
        self.commit_parent_index = parent_index;
        self.selected_commit_file_path = None;
        self.commit_file_diff = None;
        self.commit_file_diff_seq = self.commit_file_diff_seq.wrapping_add(1);
        self.commit_file_diff_loading = false;

        let Some(commit) = commit else {
            self.commit_detail_seq = self.commit_detail_seq.wrapping_add(1);
            self.commit_detail = None;
            self.commit_detail_loading = false;
            cx.notify();
            return;
        };

        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };

        self.commit_detail_seq = self.commit_detail_seq.wrapping_add(1);
        let req_id = self.commit_detail_seq;
        self.commit_detail_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    graph_builder::get_commit_details_with_options(
                        &repo_path,
                        &commit.sha,
                        parent_index,
                    )
                })
                .await;

            let _ = this.update(cx, |s, cx| {
                if s.commit_detail_seq != req_id {
                    return;
                }
                s.commit_detail_loading = false;
                match res {
                    Ok(detail) => {
                        let first_file = detail.changed_files.first().map(|f| f.path.clone());
                        s.commit_detail = Some(detail);
                        if first_file.is_some() {
                            s.select_commit_file(first_file, false, cx);
                        }
                    }
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 切换合并提交的基准父提交索引并重载详情
    pub fn set_commit_parent_index(&mut self, parent_index: usize, cx: &mut Context<Self>) {
        let Some(commit) = self.selected_commit.clone() else {
            return;
        };
        self.select_commit(Some(commit), Some(parent_index), cx);
    }

    /// 选中历史提交中的变更文件并加载 Diff（后端命令 #17，受 `commit_file_diff_seq` 保护）
    pub fn select_commit_file(
        &mut self,
        file_path: Option<String>,
        force_full: bool,
        cx: &mut Context<Self>,
    ) {
        self.selected_commit_file_path = file_path.clone();
        let Some(file_path) = file_path else {
            self.commit_file_diff_seq = self.commit_file_diff_seq.wrapping_add(1);
            self.commit_file_diff = None;
            self.commit_file_diff_loading = false;
            cx.notify();
            return;
        };

        let (Some(repo_path), Some(commit)) = (self.repo_path.clone(), self.selected_commit.clone())
        else {
            return;
        };
        let parent_index = self.commit_parent_index;
        let ignore_ws = self.diff_ignore_whitespace;

        self.commit_file_diff_seq = self.commit_file_diff_seq.wrapping_add(1);
        let req_id = self.commit_file_diff_seq;
        self.commit_file_diff_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    diff_generator::get_commit_file_diff(
                        &repo_path,
                        &commit.sha,
                        &file_path,
                        parent_index,
                        ignore_ws,
                        force_full,
                    )
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.commit_file_diff_seq != req_id {
                    return;
                }
                s.commit_file_diff_loading = false;
                match res {
                    Ok(diff) => s.commit_file_diff = Some(diff),
                    Err(err) => s.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ========================================================================
    // 分支与历史高阶操作
    // ========================================================================

    /// 检出分支（后端命令 #24: `checkout_branch`）
    pub fn checkout_branch(&mut self, branch_name: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let bn = branch_name.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::checkout_branch(&p, &bn) })
                .await;
            match res {
                Ok(_) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::info(format!("已切换至分支 {branch_name}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 游离检出指定提交（后端命令 #25: `checkout_commit`）
    pub fn checkout_commit(&mut self, commit_id: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let cid = commit_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move { operations::checkout_commit(&p, &cid) })
                .await;
            match res {
                Ok(_) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices.push_back(Notice::info(format!(
                            "已游离检出提交 {}",
                            short_sha(&commit_id)
                        )));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 新建分支（后端命令 #26: `create_branch_with_options`）
    pub fn create_branch(
        &mut self,
        branch_name: String,
        checkout: bool,
        start_point: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_start = normalize_opt_str(start_point);
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let bn = branch_name.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    remote_and_branch::create_branch_with_options(
                        &p,
                        &bn,
                        checkout,
                        clean_start.as_deref(),
                    )
                })
                .await;
            match res {
                Ok(_) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let msg = if checkout {
                        format!("已创建并切换至分支 {branch_name}")
                    } else {
                        format!("已创建分支 {branch_name}")
                    };
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices.push_back(Notice::success(msg));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 在指定起点创建分支（`create_branch` 便捷封装）
    pub fn create_branch_at(
        &mut self,
        branch_name: String,
        start_point: String,
        checkout: bool,
        cx: &mut Context<Self>,
    ) {
        self.create_branch(branch_name, checkout, Some(start_point), cx);
    }

    /// 重命名本地分支（后端命令 #27: `rename_branch`）
    pub fn rename_branch(
        &mut self,
        old_name: String,
        new_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let nn = new_name.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::rename_branch(&p, &old_name, &nn) })
                .await;
            match res {
                Ok(_) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success(format!("已将分支重命名为 {new_name}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 合并分支（后端命令 #28: `merge_branch`；发生冲突时自动切回 Changes 视图）
    pub fn merge_branch(&mut self, branch_name: String, no_ff: bool, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let bn = branch_name.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::merge_branch(&p, &bn, no_ff) })
                .await;
            match res {
                Ok(op) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    apply_operation_outcome(
                        &this,
                        cx,
                        op,
                        format!("合并 '{branch_name}' 产生冲突，请前往变动面板解决"),
                        format!("已合并分支 {branch_name}"),
                    );
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 删除分支（后端命令 #29: `delete_branch`）
    ///
    /// 返回 `Task<Result<String, GitError>>`，调用方可捕获 `GitErrorCode::BranchNotMerged`
    /// 以触发二段 `-D` 强制删除确认弹窗。
    #[must_use = "请 await 或 detach 返回的 Task，否则删除分支不会执行"]
    pub fn delete_branch(
        &mut self,
        branch_name: String,
        force: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, GitError>> {
        let Some(repo_path) = self.repo_path.clone() else {
            return Task::ready(Err(GitError::new(
                GitErrorCode::RepoNotFound,
                "当前未打开仓库",
            )));
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let bn = branch_name.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::delete_branch(&p, &bn, force) })
                .await;

            match res {
                Ok(output) => {
                    let p_branches = repo_path.clone();
                    let branches_res = cx
                        .background_executor()
                        .spawn(async move { repo_manager::get_branches(&p_branches) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if let Ok(mut list) = branches_res {
                            sort_branch_list(&mut list);
                            s.current_branch = s
                                .repo_info
                                .as_ref()
                                .and_then(|r| r.current_branch.clone())
                                .or_else(|| list.current_branch.clone());
                            s.branches = Some(list);
                        }
                        s.pending_notices
                            .push_back(Notice::info(format!("已删除分支 {branch_name}")));
                        cx.notify();
                    });
                    do_load_commits(
                        this.clone(),
                        cx,
                        DEFAULT_COMMITS_PAGE_SIZE,
                        0,
                        LoadCommitsOptions::default(),
                    )
                    .await;
                    let _ = this.update(cx, |s, cx| {
                        s.loading = false;
                        cx.notify();
                    });
                    Ok(output)
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err.clone());
                        s.loading = false;
                        cx.notify();
                    });
                    Err(err)
                }
            }
        })
    }

    /// 遴选提交（后端命令 #30: `cherry_pick_commit`；冲突时自动切回 Changes）
    pub fn cherry_pick_commit(&mut self, commit_id: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let cid = commit_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move { operations::cherry_pick_commit(&p, &cid) })
                .await;
            match res {
                Ok(op) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    apply_operation_outcome(
                        &this,
                        cx,
                        op,
                        "Cherry-pick 产生冲突，请前往变动面板解决".to_string(),
                        format!("已遴选提交 {}", short_sha(&commit_id)),
                    );
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 还原提交（后端命令 #31: `revert_commit`；冲突时自动切回 Changes）
    pub fn revert_commit(&mut self, commit_id: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let cid = commit_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move { operations::revert_commit(&p, &cid) })
                .await;
            match res {
                Ok(op) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    apply_operation_outcome(
                        &this,
                        cx,
                        op,
                        "Revert 产生冲突，请前往变动面板解决".to_string(),
                        format!("已回滚提交 {}", short_sha(&commit_id)),
                    );
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 重置当前分支到目标提交（后端命令 #32: `reset_to_commit`）
    pub fn reset_to_commit(&mut self, commit_id: String, mode: ResetMode, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let cid = commit_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move { operations::reset_to_commit(&p, &cid, mode) })
                .await;
            match res {
                Ok(op) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let fallback = format!("已重置至 {} ({mode:?})", short_sha(&commit_id));
                    let msg = if op.message.trim().is_empty() {
                        fallback
                    } else {
                        op.message
                    };
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices.push_back(Notice::info(msg));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    // ========================================================================
    // Tag 标签管理
    // ========================================================================

    /// 加载标签列表（后端命令 #37: `list_tags`）
    pub fn load_tags(&mut self, cx: &mut Context<Self>) {
        if self.repo_path.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            do_load_tags(this, cx).await;
        })
        .detach();
    }

    /// 创建标签（后端命令 #38: `create_tag`）
    pub fn create_tag(
        &mut self,
        name: String,
        target_sha: Option<String>,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_target = normalize_opt_str(target_sha);
        let clean_msg = normalize_opt_str(message);
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let tn = name.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    operations::create_tag(&p, &tn, clean_target.as_deref(), clean_msg.as_deref())
                })
                .await;
            match res {
                Ok(_) => {
                    let tags_this = this.clone();
                    let commits_this = this.clone();
                    let t_tags = cx.spawn(async move |sub_cx| {
                        do_load_tags(tags_this, sub_cx).await;
                    });
                    let t_commits = cx.spawn(async move |sub_cx| {
                        do_load_commits(
                            commits_this,
                            sub_cx,
                            DEFAULT_COMMITS_PAGE_SIZE,
                            0,
                            LoadCommitsOptions::default(),
                        )
                        .await;
                    });
                    t_tags.await;
                    t_commits.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success(format!("已创建标签 {name}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 删除本地标签（后端命令 #39: `delete_tag`）
    pub fn delete_tag(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let tn = name.clone();
            let res = cx
                .background_executor()
                .spawn(async move { operations::delete_tag(&p, &tn) })
                .await;
            match res {
                Ok(_) => {
                    let tags_this = this.clone();
                    let commits_this = this.clone();
                    let t_tags = cx.spawn(async move |sub_cx| {
                        do_load_tags(tags_this, sub_cx).await;
                    });
                    let t_commits = cx.spawn(async move |sub_cx| {
                        do_load_commits(
                            commits_this,
                            sub_cx,
                            DEFAULT_COMMITS_PAGE_SIZE,
                            0,
                            LoadCommitsOptions::default(),
                        )
                        .await;
                    });
                    t_tags.await;
                    t_commits.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::info(format!("已删除标签 {name}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    // ========================================================================
    // 远程同步（Push / Pull / Fetch）
    // ========================================================================

    /// 推送至远端（后端命令 #34: `git_push`）
    pub fn push_repo(
        &mut self,
        remote: Option<String>,
        branch: Option<String>,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_remote = normalize_opt_str(remote);
        let clean_branch = normalize_opt_str(branch);
        self.sync_loading = true;
        self.sync_action = Some(SyncAction::Push);
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    remote_and_branch::push(
                        &p,
                        clean_remote.as_deref(),
                        clean_branch.as_deref(),
                        force,
                    )
                })
                .await;
            match res {
                Ok(_) => {
                    let commits_this = this.clone();
                    let status_this = this.clone();
                    let t_commits = cx.spawn(async move |sub_cx| {
                        do_load_commits(
                            commits_this,
                            sub_cx,
                            DEFAULT_COMMITS_PAGE_SIZE,
                            0,
                            LoadCommitsOptions::default(),
                        )
                        .await;
                    });
                    let t_status = cx.spawn(async move |sub_cx| {
                        do_refresh_status(status_this, sub_cx, true).await;
                    });
                    t_commits.await;
                    t_status.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success("推送至远程仓库成功"));
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 从远端拉取（后端命令 #35: `git_pull`）
    pub fn pull_repo(
        &mut self,
        remote: Option<String>,
        branch: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_remote = normalize_opt_str(remote);
        let clean_branch = normalize_opt_str(branch);
        self.sync_loading = true;
        self.sync_action = Some(SyncAction::Pull);
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    remote_and_branch::pull(
                        &p,
                        clean_remote.as_deref(),
                        clean_branch.as_deref(),
                    )
                })
                .await;
            match res {
                Ok(_) => {
                    let _ = do_open_repo(this.clone(), cx, repo_path, false).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success("拉取远程更新成功"));
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 抓取远端引用更新（后端命令 #36: `git_fetch`）
    pub fn fetch_repo(&mut self, remote: Option<String>, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_remote = normalize_opt_str(remote);
        self.sync_loading = true;
        self.sync_action = Some(SyncAction::Fetch);
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::fetch(&p, clean_remote.as_deref()) })
                .await;
            match res {
                Ok(_) => {
                    let p_branches = repo_path.clone();
                    let branches_res = cx
                        .background_executor()
                        .spawn(async move { repo_manager::get_branches(&p_branches) })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if let Ok(mut list) = branches_res {
                            sort_branch_list(&mut list);
                            s.current_branch = s
                                .repo_info
                                .as_ref()
                                .and_then(|r| r.current_branch.clone())
                                .or_else(|| list.current_branch.clone());
                            s.branches = Some(list);
                        }
                        cx.notify();
                    });

                    let commits_this = this.clone();
                    let tags_this = this.clone();
                    let t_commits = cx.spawn(async move |sub_cx| {
                        do_load_commits(
                            commits_this,
                            sub_cx,
                            DEFAULT_COMMITS_PAGE_SIZE,
                            0,
                            LoadCommitsOptions::default(),
                        )
                        .await;
                    });
                    let t_tags = cx.spawn(async move |sub_cx| {
                        do_load_tags(tags_this, sub_cx).await;
                    });
                    t_commits.await;
                    t_tags.await;

                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::info("已抓取远程最新分支与标签"));
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.sync_loading = false;
                        s.sync_action = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    // ========================================================================
    // Stash 储藏管理
    // ========================================================================

    /// 保存当前变动至 Stash（后端命令 #40: `stash_save`）
    pub fn stash_save(
        &mut self,
        message: Option<String>,
        include_untracked: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        let clean_msg = normalize_opt_str(message);
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    remote_and_branch::stash_save(&p, clean_msg.as_deref(), include_untracked)
                })
                .await;
            match res {
                Ok(_) => {
                    let status_this = this.clone();
                    let stashes_this = this.clone();
                    let t_status = cx.spawn(async move |sub_cx| {
                        do_refresh_status(status_this, sub_cx, true).await;
                    });
                    let t_stashes = cx.spawn(async move |sub_cx| {
                        do_load_stashes(stashes_this, sub_cx).await;
                    });
                    t_status.await;
                    t_stashes.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success("已将当前变动保存到储藏列表"));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 弹出并恢复 Stash（后端命令 #41: `stash_pop`）
    pub fn stash_pop(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::stash_pop(&p, index) })
                .await;
            match res {
                Ok(_) => {
                    let status_this = this.clone();
                    let stashes_this = this.clone();
                    let t_status = cx.spawn(async move |sub_cx| {
                        do_refresh_status(status_this, sub_cx, true).await;
                    });
                    let t_stashes = cx.spawn(async move |sub_cx| {
                        do_load_stashes(stashes_this, sub_cx).await;
                    });
                    t_status.await;
                    t_stashes.await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success("已弹出并恢复储藏内容"));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 应用指定 Stash（不删除条目，后端命令 #42: `stash_apply`）
    pub fn stash_apply(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::stash_apply(&p, index) })
                .await;
            match res {
                Ok(_) => {
                    do_refresh_status(this.clone(), cx, true).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::success(format!("已应用 stash@{{{index}}}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 丢弃指定 Stash（后端命令 #43: `stash_drop`）
    pub fn stash_drop(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::stash_drop(&p, index) })
                .await;
            match res {
                Ok(_) => {
                    do_load_stashes(this.clone(), cx).await;
                    let _ = this.update(cx, |s, cx| {
                        s.pending_notices
                            .push_back(Notice::info(format!("已丢弃 stash@{{{index}}}")));
                        s.loading = false;
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        s.error = Some(err);
                        s.loading = false;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 刷新 Stash 列表并清空文件展开缓存（后端命令 #45，失败兜底 #44）
    pub fn load_stashes(&mut self, cx: &mut Context<Self>) {
        if self.repo_path.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            do_load_stashes(this, cx).await;
        })
        .detach();
    }

    /// 按需加载指定 Stash 条目的变更文件清单（后端命令 #46: `stash_show_files`）
    pub fn load_stash_files(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(repo_path) = self.repo_path.clone() else {
            return;
        };
        if self.stash_files_loading.contains(&index) {
            return;
        }
        self.stash_files_loading.insert(index);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let p = repo_path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { remote_and_branch::stash_show_files(&p, index) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.stash_files_loading.remove(&index);
                if s.repo_path
                    .as_deref()
                    .is_some_and(|cur| paths_equal(cur, &repo_path))
                {
                    if let Ok(files) = res {
                        s.stash_files_map.insert(index, files);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// ============================================================================
// 可复用异步内核函数（保证复合操作期间 loading 状态连续且竞态严格受控）
// ============================================================================

/// 应用 Merge / Cherry-pick / Revert 的操作结果提示与视图联动
fn apply_operation_outcome(
    this: &WeakEntity<GitAppState>,
    cx: &mut AsyncApp,
    op: OperationResult,
    conflict_fallback: String,
    success_fallback: String,
) {
    let _ = this.update(cx, |s, cx| {
        if op.has_conflicts {
            s.active_view = ActiveView::Changes;
            let msg = if op.message.trim().is_empty() {
                conflict_fallback
            } else {
                op.message
            };
            s.pending_notices.push_back(Notice::info(msg));
        } else {
            let msg = if op.message.trim().is_empty() {
                success_fallback
            } else {
                op.message
            };
            s.pending_notices.push_back(Notice::success(msg));
        }
        s.loading = false;
        cx.notify();
    });
}

/// 打开/全量重载仓库内部实现（`manage_loading` 为 false 时由外层复合操作控制 `loading`）
async fn do_open_repo(
    this: WeakEntity<GitAppState>,
    cx: &mut AsyncApp,
    raw_path: String,
    manage_loading: bool,
) -> bool {
    let prep = this.update(cx, |s, cx| {
        s.open_repo_seq = s.open_repo_seq.wrapping_add(1);
        let req_id = s.open_repo_seq;
        let switching_repo = s
            .repo_path
            .as_deref()
            .map(|prev| !paths_equal(prev, &raw_path))
            .unwrap_or(true);
        if manage_loading {
            s.loading = true;
            s.error = None;
        }
        cx.notify();
        (req_id, switching_repo)
    });
    let Ok((req_id, switching_repo)) = prep else {
        return false;
    };

    let bg = cx.background_executor().clone();
    let info_task = {
        let p = raw_path.clone();
        bg.spawn(async move { repo_manager::open_repository(&p) })
    };
    let branches_task = {
        let p = raw_path.clone();
        bg.spawn(async move { repo_manager::get_branches(&p) })
    };
    let status_task = {
        let p = raw_path.clone();
        bg.spawn(async move { status_tracker::get_status(&p) })
    };
    let sig_task = {
        let p = raw_path.clone();
        bg.spawn(async move { repo_manager::get_signature(&p) })
    };
    let remotes_task = {
        let p = raw_path.clone();
        bg.spawn(async move { remote_and_branch::get_remotes(&p) })
    };

    let info_res = info_task.await;
    let branches_res = branches_task.await;
    let status_res = status_task.await;
    let sig_res = sig_task.await;
    let remotes_res = remotes_task.await;

    let (repo_info, mut branches, status) = match (info_res, branches_res, status_res) {
        (Ok(info), Ok(branches), Ok(status)) => (info, branches, status),
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => {
            let _ = this.update(cx, |s, cx| {
                if s.open_repo_seq == req_id {
                    s.error = Some(err);
                    if manage_loading {
                        s.loading = false;
                    }
                    cx.notify();
                }
            });
            return false;
        }
    };

    sort_branch_list(&mut branches);
    let signature = sig_res.ok().unwrap_or(RepoSignature {
        name: None,
        email: None,
    });
    let remotes = remotes_res.unwrap_or_default();
    let canonical_path = repo_info.path.clone();

    let applied = this.update(cx, |s, cx| {
        if s.open_repo_seq != req_id {
            return None;
        }
        // 作废旧的文件/详情/冲突请求
        s.file_diff_seq = s.file_diff_seq.wrapping_add(1);
        s.commit_detail_seq = s.commit_detail_seq.wrapping_add(1);
        s.commit_file_diff_seq = s.commit_file_diff_seq.wrapping_add(1);
        s.conflict_seq = s.conflict_seq.wrapping_add(1);
        s.commit_history_seq = s.commit_history_seq.wrapping_add(1);
        let commits_req_id = s.commit_history_seq;

        let next_identity_touched = if switching_repo {
            false
        } else {
            s.identity_touched
        };
        if !next_identity_touched {
            s.author_name = signature.name.clone().unwrap_or_default();
            s.author_email = signature.email.clone().unwrap_or_default();
        }
        s.identity_touched = next_identity_touched;

        let updated_repos = upsert_repo(&s.repositories, repo_info.clone());
        s.current_branch = repo_info
            .current_branch
            .clone()
            .or_else(|| branches.current_branch.clone());
        s.repo_path = Some(canonical_path.clone());
        s.repo_info = Some(repo_info);
        s.branches = Some(branches);
        s.signature = Some(signature);
        s.remotes = remotes;
        s.status = Some(status.clone());
        s.repositories = updated_repos;
        s.selected_file = None;
        s.file_diff = None;
        s.diff_loading = false;
        s.conflict_content = None;
        s.conflict_loading = false;
        s.selected_commit = None;
        s.commit_detail = None;
        s.commit_detail_loading = false;
        s.selected_commit_file_path = None;
        s.commit_file_diff = None;
        s.commit_file_diff_loading = false;
        s.commit_parent_index = None;

        if switching_repo {
            s.graph_branch_filter = None;
            s.graph_search_query.clear();
            s.stash_files_map.clear();
            s.stash_files_loading.clear();
        }
        s.commits_loading = true;
        s.persist_ui_state();

        // 选中首个变动文件（冲突优先）
        if let Some(first_file) = pick_first_available_file(&status) {
            s.select_file(Some(first_file), false, cx);
        }

        // 启动文件监听
        s.start_watching_repo(canonical_path.clone(), cx);

        let query = CommitHistoryQuery {
            branch: s.graph_branch_filter.clone(),
            include_remotes: s.graph_include_remotes,
            search: normalize_opt_str(Some(s.graph_search_query.clone())),
            file_path: None,
        };
        cx.notify();
        Some((commits_req_id, query))
    });

    let Ok(Some((commits_req_id, query))) = applied else {
        return false;
    };

    // 并行初始化提交历史、Stash 列表与 Tag 列表
    let commits_task = {
        let p = canonical_path.clone();
        bg.spawn(async move {
            graph_builder::get_commit_history_with_options(
                &p,
                DEFAULT_COMMITS_PAGE_SIZE,
                0,
                &query,
            )
        })
    };
    let stashes_task = {
        let p = canonical_path.clone();
        bg.spawn(async move {
            match remote_and_branch::stash_list_detailed(&p) {
                Ok(entries) => Ok(entries),
                Err(_) => remote_and_branch::stash_list(&p).map(parse_fallback_stash_entries),
            }
        })
    };
    let tags_task = {
        let p = canonical_path.clone();
        bg.spawn(async move { operations::list_tags(&p) })
    };

    let commits_res = commits_task.await;
    let stashes_res = stashes_task.await;
    let tags_res = tags_task.await;

    let _ = this.update(cx, |s, cx| {
        if s.open_repo_seq != req_id {
            return;
        }
        if s.commit_history_seq == commits_req_id {
            s.commits_loading = false;
            match commits_res {
                Ok(page) => {
                    let first_commit = if s.selected_commit.is_none() {
                        page.commits.first().cloned()
                    } else {
                        None
                    };
                    s.commits = page.commits;
                    s.commits_total = page.total;
                    s.commits_has_more = page.has_more;
                    if first_commit.is_some() {
                        s.select_commit(first_commit, None, cx);
                    }
                }
                Err(err) => s.error = Some(err),
            }
        }
        if let Ok(entries) = stashes_res {
            s.stashes = entries;
            s.stash_files_map.clear();
            s.stash_files_loading.clear();
        }
        if let Ok(tags) = tags_res {
            s.tags = tags;
        }
        if manage_loading {
            s.loading = false;
        }
        cx.notify();
    });

    true
}

/// 静默或显式刷新仓库状态、分支与当前选中文件 Diff
async fn do_refresh_status(this: WeakEntity<GitAppState>, cx: &mut AsyncApp, silent: bool) {
    let repo_path = this
        .read_with(cx, |s, _app| s.repo_path.clone())
        .ok()
        .flatten();
    let Some(repo_path) = repo_path else {
        return;
    };

    let bg = cx.background_executor().clone();
    let status_task = {
        let p = repo_path.clone();
        bg.spawn(async move { status_tracker::get_status(&p) })
    };
    let branches_task = {
        let p = repo_path.clone();
        bg.spawn(async move { repo_manager::get_branches(&p) })
    };
    let info_task = {
        let p = repo_path.clone();
        bg.spawn(async move { repo_manager::open_repository(&p) })
    };

    let status_res = status_task.await;
    let branches_res = branches_task.await;
    let info_res = info_task.await;

    let _ = this.update(cx, |s, cx| {
        if !s
            .repo_path
            .as_deref()
            .is_some_and(|cur| paths_equal(cur, &repo_path))
        {
            return;
        }

        let (status, mut branches) = match (status_res, branches_res) {
            (Ok(status), Ok(branches)) => (status, branches),
            (Err(err), _) | (_, Err(err)) => {
                if !silent {
                    s.error = Some(err);
                    cx.notify();
                }
                return;
            }
        };

        sort_branch_list(&mut branches);
        let next_info = info_res.ok().or_else(|| s.repo_info.clone());
        if let Some(ref info) = next_info {
            s.repositories = upsert_repo(&s.repositories, info.clone());
        }
        s.current_branch = next_info
            .as_ref()
            .and_then(|r| r.current_branch.clone())
            .or_else(|| branches.current_branch.clone());
        s.repo_info = next_info;
        s.branches = Some(branches);
        s.status = Some(status.clone());

        // 读取最新选中文件而非请求前快照，避免覆盖刷新期间的用户切换
        if let Some(sel) = s.selected_file.clone() {
            let next = find_matching_status_file(&status, &sel, None)
                .or_else(|| pick_first_available_file(&status));
            s.select_file(next, false, cx);
        } else if !status.is_clean {
            if let Some(first) = pick_first_available_file(&status) {
                s.select_file(Some(first), false, cx);
            }
        }
        cx.notify();
    });
}

/// 分页加载提交历史内部实现（受 `commit_history_seq` 保护）
async fn do_load_commits(
    this: WeakEntity<GitAppState>,
    cx: &mut AsyncApp,
    limit: usize,
    offset: usize,
    options: LoadCommitsOptions,
) {
    let prep = this.update(cx, |s, cx| {
        let repo_path = s.repo_path.clone()?;
        let append = options.append.unwrap_or(offset > 0);
        let branch = match options.branch {
            Some(v) => v,
            None => s.graph_branch_filter.clone(),
        };
        let search = match options.search {
            Some(v) => v,
            None => normalize_opt_str(Some(s.graph_search_query.clone())),
        };
        let include_remotes = options.include_remotes.unwrap_or(s.graph_include_remotes);

        s.commit_history_seq = s.commit_history_seq.wrapping_add(1);
        let req_id = s.commit_history_seq;
        if append {
            s.commits_loading_more = true;
        } else {
            s.commits_loading = true;
        }
        cx.notify();

        Some((
            req_id,
            repo_path,
            ResolvedCommitQuery {
                limit,
                offset,
                append,
                branch,
                search,
                include_remotes,
            },
        ))
    });

    let Ok(Some((req_id, repo_path, resolved))) = prep else {
        return;
    };

    let query = CommitHistoryQuery {
        branch: resolved.branch,
        include_remotes: resolved.include_remotes,
        search: resolved.search,
        file_path: None,
    };

    let res = cx
        .background_executor()
        .spawn(async move {
            graph_builder::get_commit_history_with_options(
                &repo_path,
                resolved.limit,
                resolved.offset,
                &query,
            )
        })
        .await;

    let _ = this.update(cx, |s, cx| {
        if s.commit_history_seq != req_id {
            return;
        }
        s.commits_loading = false;
        s.commits_loading_more = false;
        match res {
            Ok(page) => {
                if resolved.append {
                    let existing_shas: HashSet<String> =
                        s.commits.iter().map(|c| c.sha.clone()).collect();
                    for commit in page.commits {
                        if !existing_shas.contains(&commit.sha) {
                            s.commits.push(commit);
                        }
                    }
                } else {
                    s.commits = page.commits;
                }
                s.commits_total = page.total;
                s.commits_has_more = page.has_more;

                if !resolved.append && !s.commits.is_empty() && s.selected_commit.is_none() {
                    let first = s.commits[0].clone();
                    s.select_commit(Some(first), None, cx);
                }
            }
            Err(err) => s.error = Some(err),
        }
        cx.notify();
    });
}

/// 加载仓库标签列表内部实现
async fn do_load_tags(this: WeakEntity<GitAppState>, cx: &mut AsyncApp) {
    let repo_path = this
        .read_with(cx, |s, _app| s.repo_path.clone())
        .ok()
        .flatten();
    let Some(repo_path) = repo_path else {
        return;
    };
    let p = repo_path.clone();
    let res = cx
        .background_executor()
        .spawn(async move { operations::list_tags(&p) })
        .await;
    if let Ok(tags) = res {
        let _ = this.update(cx, |s, cx| {
            if s.repo_path
                .as_deref()
                .is_some_and(|cur| paths_equal(cur, &repo_path))
            {
                s.tags = tags;
                cx.notify();
            }
        });
    }
}

/// 加载储藏列表内部实现（优先 `stash_list_detailed`，失败兜底 `stash_list` 并清空文件缓存）
async fn do_load_stashes(this: WeakEntity<GitAppState>, cx: &mut AsyncApp) {
    let repo_path = this
        .read_with(cx, |s, _app| s.repo_path.clone())
        .ok()
        .flatten();
    let Some(repo_path) = repo_path else {
        return;
    };
    let p = repo_path.clone();
    let res = cx
        .background_executor()
        .spawn(async move {
            match remote_and_branch::stash_list_detailed(&p) {
                Ok(entries) => Ok(entries),
                Err(_) => remote_and_branch::stash_list(&p).map(parse_fallback_stash_entries),
            }
        })
        .await;
    if let Ok(entries) = res {
        let _ = this.update(cx, |s, cx| {
            if s.repo_path
                .as_deref()
                .is_some_and(|cur| paths_equal(cur, &repo_path))
            {
                s.stashes = entries;
                s.stash_files_map.clear();
                s.stash_files_loading.clear();
                cx.notify();
            }
        });
    }
}
