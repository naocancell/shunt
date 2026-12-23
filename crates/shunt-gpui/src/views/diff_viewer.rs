//! 专业代码差异对比与合并冲突解决工作台（1:1 复刻 `src/components/DiffViewer/DiffViewer.tsx`）
//!
//! 双模式复用：
//! - `DiffViewerMode::Workspace`：绑定全局 `selected_file` / `file_diff` / `conflict_content`，
//!   支持整文件与 Hunk 级 Stage/Unstage/Discard；选中冲突文件时自动内嵌渲染 `ConflictResolverPanel`
//! - `DiffViewerMode::History`：只读预览历史提交单文件差异（供 `CommitDetailPanel` 注入）
//!
//! 核心能力：
//! - Unified 行内 / Split 并排模式切换（持久化）、忽略空白、自动换行
//! - 页内搜索条（`Ctrl+F` 唤起、`Enter` / `Shift+Enter` 上下跳、`Aa` 区分大小写、命中计数与自动展开折叠 Hunk）
//! - 语法着色 + 词级行内差异 + 搜索命中（覆盖语法色）三层融合渲染
//! - 非换行模式下使用 `v_virtual_list`（定高 22px 代码行 / 28px Hunk 头）流畅渲染超大文件
//! - Hunk 级 patch 严格按 Git unified diff 规范构建，Discard 必弹 AlertDialog 二次确认

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, Entity, FocusHandle, Hsla, KeyDownEvent, Pixels,
    ScrollStrategy, Size, Subscription, Window, div, prelude::*, px, size,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, Size as UiSize, VirtualListScrollHandle, WindowExt,
    button::{Button, ButtonVariant, ButtonVariants},
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::{ScrollableElement, ScrollbarAxis},
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex, v_virtual_list,
};
use shunt_core::{DiffHunk, DiffLine, DiffLineType, FileDeltaStatus, FileDiff};

use crate::icons::{self, semantic};
use crate::persistence::DiffViewMode;
use crate::state::{GitAppState, NoticeKind};
use crate::theme::{
    self, AppThemeMode, DIFF_ROW_HEIGHT, FONT_SIZE_BASE, FONT_SIZE_DIFF, FONT_SIZE_SM,
    FONT_SIZE_XS, GitPalette, RADIUS_MD, RADIUS_SM, RADIUS_XL,
};
use crate::utils::inline_diff::{
    InlineSegment, build_split_rows, compute_hunk_inline_diff_map, is_no_newline_marker,
    strip_line_ending,
};
use crate::utils::syntax_highlight::{SyntaxLanguage, detect_language, find_line_search_ranges};
use crate::views::conflict_resolver::ConflictResolverPanel;
use crate::views::split_diff_view::{
    FlatSplitRow, GUTTER_WIDTH, HUNK_HEADER_HEIGHT, PREFIX_WIDTH, build_flat_split_rows,
    estimate_text_px, render_decorated_code_text, render_hunk_header, render_split_column_header,
    render_split_row,
};

/// 自动换行模式下最大直接展开渲染的行数保护阈值（超过则提示关闭自动换行以启用虚拟列表）
const MAX_WORD_WRAP_LINES: usize = 1500;

/// Diff 查看器运行模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffViewerMode {
    /// 工作区变动对比与冲突解决（可操作）
    Workspace,
    /// 历史提交差异只读预览
    History,
}

/// 扁平化 Unified 行（Hunk 标题条或单行代码）
enum FlatUnifiedRow {
    Header {
        hunk_idx: usize,
        header: String,
        line_count: usize,
        is_collapsed: bool,
    },
    Line {
        hunk_idx: usize,
        line_idx: usize,
        line: DiffLine,
    },
}

/// 搜索命中定位项
struct SearchMatchItem {
    key: String,
    hunk_idx: usize,
    /// 在展开后扁平列表中的目标行下标（用于滚动定位；若所在 Hunk 被折叠则在展开后重算）
    flat_row_idx: Option<usize>,
}

/// 文件状态徽标元信息 `(单字母, 中文名, 前景色, 背景色, 边框色)`
fn status_badge_meta(
    status: FileDeltaStatus,
    p: &GitPalette,
) -> (&'static str, &'static str, Hsla, Hsla, Hsla) {
    match status {
        FileDeltaStatus::Modified => ("M", "修改", p.modified, p.modified_bg, p.modified.opacity(0.25)),
        FileDeltaStatus::Added => ("A", "新增", p.added, p.added_bg, p.added.opacity(0.25)),
        FileDeltaStatus::Deleted => ("D", "删除", p.deleted, p.deleted_bg, p.deleted.opacity(0.25)),
        FileDeltaStatus::Renamed => ("R", "重命名", p.renamed, p.renamed_bg, p.renamed.opacity(0.25)),
        FileDeltaStatus::Copied => ("C", "复制", p.renamed, p.renamed_bg, p.renamed.opacity(0.25)),
        FileDeltaStatus::Untracked => ("U", "未跟踪", p.added, p.added_bg, p.added.opacity(0.25)),
        FileDeltaStatus::Conflicted => ("!", "冲突", p.conflict, p.conflict_bg, p.conflict.opacity(0.35)),
    }
}

/// 拆解文件路径为弱化目录段与文件名
fn split_breadcrumb(path: &str) -> (String, String) {
    let norm = path.replace('\\', "/");
    match norm.rfind('/') {
        Some(idx) => (norm[..=idx].to_string(), norm[idx + 1..].to_string()),
        None => (String::new(), norm),
    }
}

/// 严格按 Git Unified Diff 规范为单个 Hunk 构造合法 patch 文本
/// （1:1 复刻 `DiffViewer.tsx` 的 `buildSingleHunkPatch`）
pub fn build_single_hunk_patch(
    diff: &FileDiff,
    hunk: &DiffHunk,
    status: Option<FileDeltaStatus>,
) -> String {
    let norm_new = diff.file_path.replace('\\', "/");
    let norm_old = diff
        .old_file_path
        .as_deref()
        .unwrap_or(&diff.file_path)
        .replace('\\', "/");

    let is_new_file =
        hunk.old_start == 0 && hunk.old_lines == 0 && status == Some(FileDeltaStatus::Added);
    let is_deleted_file =
        hunk.new_start == 0 && hunk.new_lines == 0 && status == Some(FileDeltaStatus::Deleted);

    let mut lines_out = Vec::with_capacity(hunk.lines.len() + 6);
    if is_new_file {
        lines_out.push(format!("diff --git a/{norm_new} b/{norm_new}"));
        lines_out.push("new file mode 100644".to_string());
        lines_out.push("--- /dev/null".to_string());
        lines_out.push(format!("+++ b/{norm_new}"));
    } else if is_deleted_file {
        lines_out.push(format!("diff --git a/{norm_old} b/{norm_old}"));
        lines_out.push("deleted file mode 100644".to_string());
        lines_out.push(format!("--- a/{norm_old}"));
        lines_out.push("+++ /dev/null".to_string());
    } else {
        lines_out.push(format!("diff --git a/{norm_old} b/{norm_new}"));
        lines_out.push(format!("--- a/{norm_old}"));
        lines_out.push(format!("+++ b/{norm_new}"));
    }

    let hunk_header = if hunk.header.contains("@@") {
        strip_line_ending(&hunk.header).to_string()
    } else {
        format!(
            "@@ -{},{} +{},{} @@",
            hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
        )
    };
    lines_out.push(hunk_header);

    for line in &hunk.lines {
        if is_no_newline_marker(line) {
            lines_out.push("\\ No newline at end of file".to_string());
            continue;
        }
        let body = strip_line_ending(&line.content);
        let prefix = match line.line_type {
            DiffLineType::Addition => "+",
            DiffLineType::Deletion => "-",
            DiffLineType::Context => " ",
        };
        lines_out.push(format!("{prefix}{body}"));
    }

    let mut patch = lines_out.join("\n");
    patch.push('\n');
    patch
}

/// 解析当前模式下活跃的 Diff 数据源快照
struct ActiveDiffContext {
    path: Option<String>,
    old_path: Option<String>,
    status: Option<FileDeltaStatus>,
    is_staged: bool,
    is_conflicted: bool,
    loading: bool,
    diff: Option<FileDiff>,
    diff_view_mode: DiffViewMode,
    word_wrap: bool,
    ignore_whitespace: bool,
    mode: AppThemeMode,
}

impl ActiveDiffContext {
    fn from_state(s: &GitAppState, viewer_mode: DiffViewerMode) -> Self {
        match viewer_mode {
            DiffViewerMode::Workspace => {
                let sel = s.selected_file.as_ref();
                let path = sel.map(|f| f.path.clone());
                let diff = s.file_diff.clone();
                let old_path = diff
                    .as_ref()
                    .and_then(|d| d.old_file_path.clone())
                    .filter(|op| path.as_deref() != Some(op.as_str()))
                    .or_else(|| {
                        sel.and_then(|f| f.old_path.clone())
                            .filter(|op| path.as_deref() != Some(op.as_str()))
                    });
                let status = sel.map(|f| f.status);
                let is_staged = sel.is_some_and(|f| f.is_staged);
                let is_conflicted = status == Some(FileDeltaStatus::Conflicted);
                Self {
                    path,
                    old_path,
                    status,
                    is_staged,
                    is_conflicted,
                    loading: s.diff_loading,
                    diff,
                    diff_view_mode: s.diff_view_mode,
                    word_wrap: s.diff_word_wrap,
                    ignore_whitespace: s.diff_ignore_whitespace,
                    mode: s.theme,
                }
            }
            DiffViewerMode::History => {
                let path = s.selected_commit_file_path.clone();
                let diff = s.commit_file_diff.clone();
                let changed_meta = path.as_deref().and_then(|p| {
                    s.commit_detail
                        .as_ref()
                        .and_then(|d| d.changed_files.iter().find(|f| f.path == p))
                });
                let status = changed_meta.map(|f| f.status);
                let old_path = diff
                    .as_ref()
                    .and_then(|d| d.old_file_path.clone())
                    .filter(|op| path.as_deref() != Some(op.as_str()))
                    .or_else(|| {
                        changed_meta
                            .and_then(|f| f.old_path.clone())
                            .filter(|op| path.as_deref() != Some(op.as_str()))
                    });
                Self {
                    path,
                    old_path,
                    status,
                    is_staged: false,
                    is_conflicted: false,
                    loading: s.commit_file_diff_loading,
                    diff,
                    diff_view_mode: s.diff_view_mode,
                    word_wrap: s.diff_word_wrap,
                    ignore_whitespace: s.diff_ignore_whitespace,
                    mode: s.theme,
                }
            }
        }
    }

    fn switch_key(&self, viewer_mode: DiffViewerMode) -> String {
        let m = match viewer_mode {
            DiffViewerMode::Workspace => "ws",
            DiffViewerMode::History => "his",
        };
        let p = self.path.as_deref().unwrap_or("");
        format!("{m}::{p}::{}", self.is_staged)
    }
}

/// 差异对比工作台视图
pub struct DiffViewerView {
    state: Entity<GitAppState>,
    mode: DiffViewerMode,
    conflict_panel: Entity<ConflictResolverPanel>,
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    v_scroll: VirtualListScrollHandle,

    collapsed_hunks: HashSet<usize>,
    copied_path: bool,
    busy_hunk_idx: Option<usize>,

    search_open: bool,
    search_query: String,
    search_case_sensitive: bool,
    active_match_idx: usize,

    last_switch_key: String,
    /// 缓存键：`(file_path, hunk_count, additions, deletions, total_lines, view_mode)`
    cache_diff_ptr: Option<(String, usize, usize, usize, usize, DiffViewMode)>,
    cached_unified_inline: Vec<HashMap<usize, Vec<InlineSegment>>>,
    cached_unified_rows: Rc<Vec<FlatUnifiedRow>>,
    cached_unified_sizes: Rc<Vec<Size<Pixels>>>,
    cached_unified_longest: usize,
    cached_split_rows: Rc<Vec<FlatSplitRow>>,
    cached_split_sizes: Rc<Vec<Size<Pixels>>>,
    cached_split_longest: usize,

    /// 供自动跳转待滚动的行下标
    pending_scroll_row: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

impl DiffViewerView {
    /// 构造 `DiffViewerView`（`Workspace` 模式自动托管冲突解决子面板）
    pub fn new(
        state: Entity<GitAppState>,
        mode: DiffViewerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let conflict_panel = cx.new(|cx| ConflictResolverPanel::new(state.clone(), window, cx));
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("在当前差异中查找文本… (Enter 下一个 / Shift+Enter 上一个)")
        });

        let sub_state = cx.observe_in(&state, window, |this, state, window, cx| {
            let ctx = ActiveDiffContext::from_state(&state.read(cx), this.mode);
            let switch_key = ctx.switch_key(this.mode);
            if switch_key != this.last_switch_key {
                this.last_switch_key = switch_key;
                this.collapsed_hunks.clear();
                this.search_open = false;
                this.search_query.clear();
                this.active_match_idx = 0;
                this.busy_hunk_idx = None;
                this.cache_diff_ptr = None;
                this.pending_scroll_row = None;
                this.search_input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                });
                this.v_scroll.scroll_to_item(0, ScrollStrategy::Top);
            } else if this.busy_hunk_idx.is_some() && !ctx.loading {
                this.busy_hunk_idx = None;
                this.cache_diff_ptr = None;
            }
            cx.notify();
        });

        let sub_search = cx.subscribe_in(&search_input, window, |this, input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    this.search_query = input.read(cx).value().to_string();
                    this.active_match_idx = 0;
                    this.schedule_scroll_to_active_match(window, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => {
                    let delta = if *shift { -1 } else { 1 };
                    this.jump_search_match(delta, window, cx);
                }
                _ => {}
            }
        });

        Self {
            state,
            mode,
            conflict_panel,
            focus_handle: cx.focus_handle(),
            search_input,
            v_scroll: VirtualListScrollHandle::new(),
            collapsed_hunks: HashSet::new(),
            copied_path: false,
            busy_hunk_idx: None,
            search_open: false,
            search_query: String::new(),
            search_case_sensitive: false,
            active_match_idx: 0,
            last_switch_key: String::new(),
            cache_diff_ptr: None,
            cached_unified_inline: Vec::new(),
            cached_unified_rows: Rc::new(Vec::new()),
            cached_unified_sizes: Rc::new(Vec::new()),
            cached_unified_longest: 0,
            cached_split_rows: Rc::new(Vec::new()),
            cached_split_sizes: Rc::new(Vec::new()),
            cached_split_longest: 0,
            pending_scroll_row: None,
            _subscriptions: vec![sub_state, sub_search],
        }
    }

    /// 重建 Unified / Split 扁平缓存与行内差异映射
    fn ensure_cache(&mut self, diff: &FileDiff, view_mode: DiffViewMode) {
        let key = (
            diff.file_path.clone(),
            diff.hunks.len(),
            diff.additions,
            diff.deletions,
            diff.total_lines,
            view_mode,
        );
        // 折叠变更时通过 force_rebuild_cache 主动清空 cache_diff_ptr
        if self.cache_diff_ptr.as_ref() == Some(&key) {
            return;
        }
        self.cache_diff_ptr = Some(key);

        match view_mode {
            DiffViewMode::Unified => {
                let mut inline_maps = Vec::with_capacity(diff.hunks.len());
                let mut flat = Vec::new();
                let mut sizes = Vec::new();
                let mut longest_idx = 0usize;
                let mut max_w = 0.0f32;

                for (hunk_idx, hunk) in diff.hunks.iter().enumerate() {
                    let is_collapsed = self.collapsed_hunks.contains(&hunk_idx);
                    inline_maps.push(compute_hunk_inline_diff_map(&hunk.lines));

                    let hw = estimate_text_px(&hunk.header) + 260.0;
                    if hw > max_w {
                        max_w = hw;
                        longest_idx = flat.len();
                    }
                    flat.push(FlatUnifiedRow::Header {
                        hunk_idx,
                        header: hunk.header.clone(),
                        line_count: hunk.lines.len(),
                        is_collapsed,
                    });
                    sizes.push(size(px(hw), px(HUNK_HEADER_HEIGHT)));

                    if !is_collapsed {
                        for (line_idx, line) in hunk.lines.iter().enumerate() {
                            let lw = estimate_text_px(&line.content)
                                + GUTTER_WIDTH * 2.0
                                + PREFIX_WIDTH
                                + 40.0;
                            if lw > max_w {
                                max_w = lw;
                                longest_idx = flat.len();
                            }
                            flat.push(FlatUnifiedRow::Line {
                                hunk_idx,
                                line_idx,
                                line: line.clone(),
                            });
                            sizes.push(size(px(lw), px(DIFF_ROW_HEIGHT)));
                        }
                    }
                }

                self.cached_unified_inline = inline_maps;
                self.cached_unified_rows = Rc::new(flat);
                self.cached_unified_sizes = Rc::new(sizes);
                self.cached_unified_longest = longest_idx;
            }
            DiffViewMode::Split => {
                let (flat, sizes, longest) =
                    build_flat_split_rows(&diff.hunks, &self.collapsed_hunks);
                self.cached_split_rows = Rc::new(flat);
                self.cached_split_sizes = Rc::new(sizes);
                self.cached_split_longest = longest;
            }
        }
    }

    /// 切换指定 Hunk 折叠/展开并强制重建扁平缓存
    fn toggle_hunk(&mut self, hunk_idx: usize, cx: &mut Context<Self>) {
        if !self.collapsed_hunks.remove(&hunk_idx) {
            self.collapsed_hunks.insert(hunk_idx);
        }
        self.cache_diff_ptr = None;
        cx.notify();
    }

    /// 收集当前 Diff 在当前布局模式下的所有搜索命中
    fn collect_search_matches(&self, diff: &FileDiff, view_mode: DiffViewMode) -> Vec<SearchMatchItem> {
        if self.search_query.is_empty() || diff.is_binary {
            return Vec::new();
        }
        let mut matches = Vec::new();
        let mut flat_row_cursor = 0usize;

        match view_mode {
            DiffViewMode::Unified => {
                for (hunk_idx, hunk) in diff.hunks.iter().enumerate() {
                    let is_collapsed = self.collapsed_hunks.contains(&hunk_idx);
                    flat_row_cursor += 1; // Hunk 头
                    for (line_idx, line) in hunk.lines.iter().enumerate() {
                        let target_row = if is_collapsed { None } else { Some(flat_row_cursor) };
                        if !is_collapsed {
                            flat_row_cursor += 1;
                        }
                        if is_no_newline_marker(line) {
                            continue;
                        }
                        let clean = strip_line_ending(&line.content);
                        let ranges = find_line_search_ranges(
                            clean,
                            &self.search_query,
                            self.search_case_sensitive,
                            &format!("u:{hunk_idx}:{line_idx}"),
                        );
                        for r in ranges {
                            matches.push(SearchMatchItem {
                                key: r.match_key,
                                hunk_idx,
                                flat_row_idx: target_row,
                            });
                        }
                    }
                }
            }
            DiffViewMode::Split => {
                for (hunk_idx, hunk) in diff.hunks.iter().enumerate() {
                    let is_collapsed = self.collapsed_hunks.contains(&hunk_idx);
                    flat_row_cursor += 1; // Hunk 头
                    for row in build_split_rows(&hunk.lines) {
                        let target_row = if is_collapsed { None } else { Some(flat_row_cursor) };
                        if !is_collapsed {
                            flat_row_cursor += 1;
                        }
                        // context 行仅计左侧一次以免计数翻倍；修改行左右独立计入
                        if let Some(ref left) = row.left
                            && !is_no_newline_marker(left)
                        {
                            let ranges = find_line_search_ranges(
                                strip_line_ending(&left.content),
                                &self.search_query,
                                self.search_case_sensitive,
                                &format!("s:{hunk_idx}:{}:L", row.row_index),
                            );
                            for r in ranges {
                                matches.push(SearchMatchItem {
                                    key: r.match_key,
                                    hunk_idx,
                                    flat_row_idx: target_row,
                                });
                            }
                        }
                        if row.kind != crate::utils::inline_diff::SplitRowKind::Context
                            && let Some(ref right) = row.right
                            && !is_no_newline_marker(right)
                        {
                            let ranges = find_line_search_ranges(
                                strip_line_ending(&right.content),
                                &self.search_query,
                                self.search_case_sensitive,
                                &format!("s:{hunk_idx}:{}:R", row.row_index),
                            );
                            for r in ranges {
                                matches.push(SearchMatchItem {
                                    key: r.match_key,
                                    hunk_idx,
                                    flat_row_idx: target_row,
                                });
                            }
                        }
                    }
                }
            }
        }
        matches
    }

    fn jump_search_match(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ctx = ActiveDiffContext::from_state(&self.state.read(cx), self.mode);
        let Some(ref diff) = ctx.diff else {
            return;
        };
        let matches = self.collect_search_matches(diff, ctx.diff_view_mode);
        if matches.is_empty() {
            return;
        }
        let len = matches.len() as isize;
        let next = (self.active_match_idx as isize + delta).rem_euclid(len) as usize;
        self.active_match_idx = next;
        self.schedule_scroll_to_active_match(window, cx);
        cx.notify();
    }

    fn schedule_scroll_to_active_match(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let ctx = ActiveDiffContext::from_state(&self.state.read(cx), self.mode);
        let Some(ref diff) = ctx.diff else {
            return;
        };
        let matches = self.collect_search_matches(diff, ctx.diff_view_mode);
        let Some(hit) = matches.get(self.active_match_idx) else {
            return;
        };
        if self.collapsed_hunks.contains(&hit.hunk_idx) {
            self.collapsed_hunks.remove(&hit.hunk_idx);
            self.cache_diff_ptr = None;
            // 展开后重新计算精确平铺行下标
            let recomputed = self.collect_search_matches(diff, ctx.diff_view_mode);
            if let Some(updated) = recomputed.get(self.active_match_idx) {
                self.pending_scroll_row = updated.flat_row_idx;
            }
        } else {
            self.pending_scroll_row = hit.flat_row_idx;
        }
        if let Some(row_idx) = self.pending_scroll_row.take() {
            self.v_scroll.scroll_to_item(row_idx, ScrollStrategy::Center);
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.search_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.search_query.clear();
        self.active_match_idx = 0;
        self.search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        if (mods.control || mods.platform) && key.eq_ignore_ascii_case("f") {
            let ctx = ActiveDiffContext::from_state(&self.state.read(cx), self.mode);
            if ctx.path.is_some() && !ctx.is_conflicted {
                cx.stop_propagation();
                self.open_search(window, cx);
            }
        } else if key == "escape" && self.search_open {
            cx.stop_propagation();
            self.close_search(window, cx);
        }
    }

    fn copy_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
        self.copied_path = true;
        self.state.update(cx, |s, cx| {
            s.show_notice(NoticeKind::Info, format!("已复制文件路径：{path}"), cx);
        });
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.copied_path = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn force_load_full(&self, cx: &mut Context<Self>) {
        match self.mode {
            DiffViewerMode::Workspace => {
                let sel = self.state.read(cx).selected_file.clone();
                if sel.is_some() {
                    self.state.update(cx, |s, cx| s.select_file(sel, true, cx));
                }
            }
            DiffViewerMode::History => {
                let path = self.state.read(cx).selected_commit_file_path.clone();
                if path.is_some() {
                    self.state
                        .update(cx, |s, cx| s.select_commit_file(path, true, cx));
                }
            }
        }
    }

    fn stage_or_unstage_hunk(
        &mut self,
        file_path: String,
        is_staged: bool,
        patch: String,
        hunk_idx: usize,
        cx: &mut Context<Self>,
    ) {
        self.busy_hunk_idx = Some(hunk_idx);
        self.state.update(cx, |s, cx| {
            if is_staged {
                s.unstage_hunk(file_path, patch, cx);
            } else {
                s.stage_hunk(file_path, patch, cx);
            }
        });
        cx.notify();
    }

    fn open_discard_hunk_dialog(
        &mut self,
        file_path: String,
        hunk_header: String,
        patch: String,
        hunk_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let desc = format!(
            "确定要放弃文件 {file_path} 中区块「{hunk_header}」的工作区修改吗？\n\n警告：放弃代码块会直接反向覆写工作区文件，该区块未暂存的修改将永久丢失。"
        );
        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let entity = entity.clone();
            let file_path = file_path.clone();
            let patch = patch.clone();
            alert
                .title("确认放弃此变更块？")
                .description(desc.clone())
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .cancel_text("取消")
                        .ok_text("确认放弃此块")
                        .ok_variant(ButtonVariant::Danger),
                )
                .on_ok(move |_ev, _window, cx| {
                    entity.update(cx, |this, cx| {
                        this.busy_hunk_idx = Some(hunk_idx);
                        this.state.update(cx, |s, cx| {
                            s.discard_hunk(file_path.clone(), patch.clone(), cx);
                        });
                        cx.notify();
                    });
                    true
                })
        });
    }

    /// 构造单个 Hunk 标题栏右侧的操作按钮列表
    fn build_hunk_actions(
        &self,
        diff: &FileDiff,
        hunk: &DiffHunk,
        hunk_idx: usize,
        ctx: &ActiveDiffContext,
        p: &GitPalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let can_show = self.mode == DiffViewerMode::Workspace
            && ctx.path.is_some()
            && !ctx.is_conflicted
            && !diff.is_binary
            && !diff.is_truncated
            && ctx.status != Some(FileDeltaStatus::Untracked);
        if !can_show {
            return Vec::new();
        }
        let Some(ref file_path) = ctx.path else {
            return Vec::new();
        };

        let is_busy = self.busy_hunk_idx == Some(hunk_idx);
        let disabled = is_busy || ctx.ignore_whitespace;
        let ws_tip = "已开启「忽略空白」，请先关闭该选项后再执行按块操作";
        let patch = build_single_hunk_patch(diff, hunk, ctx.status);

        if ctx.is_staged {
            let fp = file_path.clone();
            let tip = if ctx.ignore_whitespace {
                ws_tip
            } else {
                "将此变更块撤出暂存区"
            };
            vec![
                Button::new(ElementId::Name(format!("hunk-unstage-{hunk_idx}").into()))
                    .outline()
                    .xsmall()
                    .disabled(disabled)
                    .loading(is_busy)
                    .icon(icons::icon(semantic::MINUS).size(px(12.0)).text_color(p.modified))
                    .label("取消暂存此块")
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                        cx.stop_propagation();
                        this.stage_or_unstage_hunk(fp.clone(), true, patch.clone(), hunk_idx, cx);
                    }))
                    .into_any_element(),
            ]
        } else {
            let fp_stage = file_path.clone();
            let patch_stage = patch.clone();
            let fp_disc = file_path.clone();
            let header_disc = hunk.header.clone();
            let patch_disc = patch;
            let stage_tip = if ctx.ignore_whitespace {
                ws_tip
            } else {
                "仅暂存此变更块到暂存区"
            };
            let disc_tip = if ctx.ignore_whitespace {
                ws_tip
            } else {
                "永久放弃此变更块的工作区改动"
            };

            vec![
                Button::new(ElementId::Name(format!("hunk-stage-{hunk_idx}").into()))
                    .outline()
                    .xsmall()
                    .disabled(disabled)
                    .loading(is_busy)
                    .icon(icons::icon(semantic::PLUS).size(px(12.0)).text_color(p.added))
                    .label("暂存此块")
                    .tooltip(stage_tip)
                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                        cx.stop_propagation();
                        this.stage_or_unstage_hunk(
                            fp_stage.clone(),
                            false,
                            patch_stage.clone(),
                            hunk_idx,
                            cx,
                        );
                    }))
                    .into_any_element(),
                Button::new(ElementId::Name(format!("hunk-discard-{hunk_idx}").into()))
                    .outline()
                    .xsmall()
                    .disabled(disabled)
                    .icon(icons::icon(semantic::ROTATE_CCW).size(px(12.0)).text_color(p.deleted))
                    .label("放弃此块")
                    .tooltip(disc_tip)
                    .on_click(cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.open_discard_hunk_dialog(
                            fp_disc.clone(),
                            header_disc.clone(),
                            patch_disc.clone(),
                            hunk_idx,
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
            ]
        }
    }

    /// 渲染单行 Unified 代码行
    #[allow(clippy::too_many_arguments)]
    fn render_unified_line(
        hunk_idx: usize,
        line_idx: usize,
        line: &DiffLine,
        language: SyntaxLanguage,
        inline_segments: Option<&[InlineSegment]>,
        word_wrap: bool,
        search_query: &str,
        search_case_sensitive: bool,
        active_match_key: Option<&str>,
        mode: AppThemeMode,
        p: &GitPalette,
        mono_font: gpui::SharedString,
    ) -> AnyElement {
        let is_marker = is_no_newline_marker(line);
        let (row_bg, hover_bg, gutter_bg, prefix_color, prefix, inline_bg) = if is_marker {
            (p.panel.opacity(0.4), p.panel.opacity(0.55), p.panel.opacity(0.4), p.faint, "\\", None)
        } else {
            match line.line_type {
                DiffLineType::Addition => {
                    (p.added_bg, p.added_bg_em, p.added_bg, p.added, "+", Some(p.inline_add_bg))
                }
                DiffLineType::Deletion => (
                    p.deleted_bg,
                    p.deleted_bg_em,
                    p.deleted_bg,
                    p.deleted,
                    "-",
                    Some(p.inline_del_bg),
                ),
                DiffLineType::Context => (
                    gpui::transparent_black(),
                    p.hover.opacity(0.4),
                    p.panel.opacity(0.25),
                    p.faint.opacity(0.6),
                    " ",
                    None,
                ),
            }
        };

        let code_el = if is_marker {
            div()
                .italic()
                .text_color(p.faint)
                .child(strip_line_ending(&line.content).to_string())
                .into_any_element()
        } else {
            render_decorated_code_text(
                &line.content,
                language,
                inline_segments,
                inline_bg,
                search_query,
                search_case_sensitive,
                &format!("u:{hunk_idx}:{line_idx}"),
                active_match_key,
                mode,
                p,
            )
            .into_any_element()
        };

        h_flex()
            .w_full()
            .items_stretch()
            .when(word_wrap, |el| el.min_h(px(DIFF_ROW_HEIGHT)))
            .when(!word_wrap, |el| el.h(px(DIFF_ROW_HEIGHT)))
            .line_height(px(DIFF_ROW_HEIGHT))
            .bg(row_bg)
            .hover(move |s| s.bg(hover_bg))
            .child(
                div()
                    .w(px(GUTTER_WIDTH))
                    .px(px(6.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .items_center()
                    .bg(gutter_bg)
                    .font_family(mono_font.clone())
                    .text_size(px(FONT_SIZE_XS))
                    .text_color(p.faint.opacity(0.75))
                    .child(line.old_lineno.map(|n| n.to_string()).unwrap_or_default()),
            )
            .child(
                div()
                    .w(px(GUTTER_WIDTH))
                    .px(px(6.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .items_center()
                    .bg(gutter_bg)
                    .border_r_1()
                    .border_color(p.border_muted.opacity(0.8))
                    .font_family(mono_font.clone())
                    .text_size(px(FONT_SIZE_XS))
                    .text_color(p.faint.opacity(0.75))
                    .child(line.new_lineno.map(|n| n.to_string()).unwrap_or_default()),
            )
            .child(
                div()
                    .w(px(PREFIX_WIDTH))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .font_family(mono_font.clone())
                    .text_size(px(FONT_SIZE_SM))
                    .text_color(prefix_color)
                    .child(prefix),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.0))
                    .font_family(mono_font)
                    .text_size(px(FONT_SIZE_DIFF))
                    .text_color(p.text)
                    .when(!word_wrap, |el| el.whitespace_nowrap())
                    .child(code_el),
            )
            .into_any_element()
    }
}

impl Render for DiffViewerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ctx = ActiveDiffContext::from_state(&self.state.read(cx), self.mode);
        let mode = ctx.mode;
        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();

        // 空态：未选择文件
        let Some(active_path) = ctx.path.clone() else {
            return v_flex()
                .flex_1()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(32.0))
                .gap(px(8.0))
                .bg(p.bg)
                .child(
                    div()
                        .size(px(44.0))
                        .rounded(px(RADIUS_XL))
                        .bg(p.panel)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icons::icon(semantic::EYE).size(px(20.0)).text_color(p.faint)),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.muted)
                        .child(if self.mode == DiffViewerMode::History {
                            "在左侧选择变更文件以查看历史差异"
                        } else {
                            "未选择文件"
                        }),
                )
                .child(
                    div()
                        .text_size(px(FONT_SIZE_SM))
                        .text_color(p.faint)
                        .child(if self.mode == DiffViewerMode::History {
                            "从提交文件列表中点击任意文件查看历史差异"
                        } else {
                            "从左侧更改列表中点击文件查看行内或并排差异"
                        }),
                )
                .into_any_element();
        };

        let (dir_seg, file_name) = split_breadcrumb(&active_path);
        let badge = ctx.status.map(|st| status_badge_meta(st, &p));
        let is_workspace = self.mode == DiffViewerMode::Workspace;
        let is_conflicted = ctx.is_conflicted;
        let diff_view_mode = ctx.diff_view_mode;
        let word_wrap = ctx.word_wrap;
        let ignore_whitespace = ctx.ignore_whitespace;
        let is_staged = ctx.is_staged;
        let loaded_lines = ctx
            .diff
            .as_ref()
            .map_or(0, |d| d.hunks.iter().map(|h| h.lines.len()).sum());

        // 预计算搜索命中信息
        let (match_count, active_match_key) = if !is_conflicted
            && let Some(ref diff) = ctx.diff
            && !diff.is_binary
            && !self.search_query.is_empty()
        {
            let matches = self.collect_search_matches(diff, ctx.diff_view_mode);
            let count = matches.len();
            let key = matches
                .get(self.active_match_idx.min(count.saturating_sub(1)))
                .map(|m| m.key.clone());
            (count, key)
        } else {
            (0, None)
        };

        let copy_target = active_path.clone();
        let stage_target = active_path.clone();
        let unstage_target = active_path.clone();

        let body_el: AnyElement = if is_conflicted {
            // Workspace + 冲突文件 → 内嵌 ConflictResolverPanel
            self.conflict_panel.clone().into_any_element()
        } else if ctx.loading {
            h_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .bg(p.bg)
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.muted)
                .child(Spinner::new().with_size(UiSize::Small).color(p.accent))
                .child("正在计算代码差异…")
                .into_any_element()
        } else if let Some(ref diff) = ctx.diff {
            if diff.is_binary {
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p(px(32.0))
                    .gap(px(10.0))
                    .bg(p.bg)
                    .child(
                        div()
                            .size(px(48.0))
                            .rounded(px(RADIUS_XL))
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::icon(semantic::BINARY).size(px(22.0)).text_color(p.faint)),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child("二进制文件已变更"),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_SM))
                            .text_color(p.muted)
                            .child("该文件包含二进制数据，无法生成文本级行内差异对比。"),
                    )
                    .into_any_element()
            } else if diff.hunks.is_empty() {
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p(px(32.0))
                    .gap(px(6.0))
                    .bg(p.bg)
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_BASE))
                            .text_color(p.muted)
                            .child("该文件没有可显示的文本差异"),
                    )
                    .when(ctx.ignore_whitespace, |el| {
                        el.child(
                            div()
                                .text_size(px(FONT_SIZE_SM))
                                .text_color(p.faint)
                                .child("当前已开启「忽略空白」，可能是该文件仅包含空白符变更。"),
                        )
                    })
                    .into_any_element()
            } else {
                let language = detect_language(Some(&active_path));
                self.ensure_cache(diff, ctx.diff_view_mode);

                if ctx.word_wrap {
                    // 自动换行模式：分 Hunk 渲染可垂直滚动（超 1500 行给出性能提示）
                    let too_many_wrap = loaded_lines > MAX_WORD_WRAP_LINES;
                    let mut sections: Vec<AnyElement> = Vec::new();
                    if too_many_wrap {
                        sections.push(
                            h_flex()
                                .w_full()
                                .px(px(14.0))
                                .py(px(6.0))
                                .gap(px(8.0))
                                .bg(p.modified_bg)
                                .border_b_1()
                                .border_color(p.modified.opacity(0.3))
                                .text_size(px(FONT_SIZE_XS))
                                .text_color(p.modified)
                                .child(icons::icon(semantic::ALERT_TRIANGLE).size(px(13.0)))
                                .child(format!(
                                    "当前文件共 {loaded_lines} 行，自动换行模式仅展开前 {MAX_WORD_WRAP_LINES} 行；请关闭自动换行以启用虚拟列表流畅浏览全部内容。"
                                ))
                                .into_any_element(),
                        );
                    }

                    let mut rendered_lines = 0usize;
                    for (hunk_idx, hunk) in diff.hunks.iter().enumerate() {
                        if too_many_wrap && rendered_lines >= MAX_WORD_WRAP_LINES {
                            break;
                        }
                        let is_collapsed = self.collapsed_hunks.contains(&hunk_idx);
                        let actions = self.build_hunk_actions(diff, hunk, hunk_idx, &ctx, &p, cx);
                        let header_el = render_hunk_header(
                            ElementId::Name(format!("diff-hdr-w-{hunk_idx}").into()),
                            &hunk.header,
                            hunk.lines.len(),
                            is_collapsed,
                            &p,
                            mono_font.clone(),
                            actions,
                            {
                                let entity = cx.entity().clone();
                                move |_w, cx| {
                                    entity.update(cx, |this, cx| this.toggle_hunk(hunk_idx, cx));
                                }
                            },
                        );

                        let mut line_els = Vec::new();
                        if !is_collapsed {
                            let remain = MAX_WORD_WRAP_LINES.saturating_sub(rendered_lines);
                            let take_n = if too_many_wrap {
                                hunk.lines.len().min(remain)
                            } else {
                                hunk.lines.len()
                            };
                            rendered_lines += take_n;

                            match ctx.diff_view_mode {
                                DiffViewMode::Unified => {
                                    let inline_map = compute_hunk_inline_diff_map(&hunk.lines);
                                    for (line_idx, line) in hunk.lines.iter().take(take_n).enumerate() {
                                        line_els.push(Self::render_unified_line(
                                            hunk_idx,
                                            line_idx,
                                            line,
                                            language,
                                            inline_map.get(&line_idx).map(|v| v.as_slice()),
                                            true,
                                            &self.search_query,
                                            self.search_case_sensitive,
                                            active_match_key.as_deref(),
                                            mode,
                                            &p,
                                            mono_font.clone(),
                                        ));
                                    }
                                }
                                DiffViewMode::Split => {
                                    for row in build_split_rows(&hunk.lines[..take_n]) {
                                        line_els.push(render_split_row(
                                            hunk_idx,
                                            &row,
                                            language,
                                            true,
                                            &self.search_query,
                                            self.search_case_sensitive,
                                            active_match_key.as_deref(),
                                            mode,
                                            &p,
                                            mono_font.clone(),
                                        ));
                                    }
                                }
                            }
                        }

                        sections.push(
                            v_flex()
                                .w_full()
                                .child(header_el)
                                .children(line_els)
                                .into_any_element(),
                        );
                    }

                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .bg(p.bg)
                        .when(ctx.diff_view_mode == DiffViewMode::Split, |el| {
                            el.child(render_split_column_header(&p, mono_font.clone()))
                        })
                        .child(
                            div()
                                .id("diff-wrap-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(v_flex().w_full().children(sections)),
                        )
                        .into_any_element()
                } else {
                    // 非换行模式：`v_virtual_list` 定高虚拟列表 + 双轴滚动条（超大文件零卡顿）
                    let search_query = self.search_query.clone();
                    let case_sensitive = self.search_case_sensitive;
                    let active_key = active_match_key.clone();
                    let mono = mono_font.clone();
                    let diff_clone = diff.clone();
                    let view_mode = ctx.diff_view_mode;

                    let (item_sizes, longest_idx) = match view_mode {
                        DiffViewMode::Unified => (
                            self.cached_unified_sizes.clone(),
                            self.cached_unified_longest,
                        ),
                        DiffViewMode::Split => (
                            self.cached_split_sizes.clone(),
                            self.cached_split_longest,
                        ),
                    };
                    let safe_longest = longest_idx.min(item_sizes.len().saturating_sub(1));

                    let vlist = v_virtual_list(
                        cx.entity().clone(),
                        "diff-virtual-list",
                        item_sizes,
                        move |this, range, _window, cx| {
                            let ctx_inner = ActiveDiffContext::from_state(&this.state.read(cx), this.mode);
                            let p_inner = theme::palette(ctx_inner.mode);
                            let mut out = Vec::with_capacity(range.len());

                            match view_mode {
                                DiffViewMode::Unified => {
                                    let rows = this.cached_unified_rows.clone();
                                    for ix in range {
                                        let Some(item) = rows.get(ix) else {
                                            continue;
                                        };
                                        match item {
                                            FlatUnifiedRow::Header {
                                                hunk_idx,
                                                header,
                                                line_count,
                                                is_collapsed,
                                            } => {
                                                let actions = diff_clone
                                                    .hunks
                                                    .get(*hunk_idx)
                                                    .map(|h| {
                                                        this.build_hunk_actions(
                                                            &diff_clone,
                                                            h,
                                                            *hunk_idx,
                                                            &ctx_inner,
                                                            &p_inner,
                                                            cx,
                                                        )
                                                    })
                                                    .unwrap_or_default();
                                                let hi = *hunk_idx;
                                                let entity = cx.entity().clone();
                                                out.push(render_hunk_header(
                                                    ElementId::Name(format!("diff-vhdr-u-{hi}").into()),
                                                    header,
                                                    *line_count,
                                                    *is_collapsed,
                                                    &p_inner,
                                                    mono.clone(),
                                                    actions,
                                                    move |_w, cx| {
                                                        entity.update(cx, |v, cx| v.toggle_hunk(hi, cx));
                                                    },
                                                ));
                                            }
                                            FlatUnifiedRow::Line {
                                                hunk_idx,
                                                line_idx,
                                                line,
                                            } => {
                                                let inline_seg = this
                                                    .cached_unified_inline
                                                    .get(*hunk_idx)
                                                    .and_then(|m| m.get(line_idx))
                                                    .map(|v| v.as_slice());
                                                out.push(Self::render_unified_line(
                                                    *hunk_idx,
                                                    *line_idx,
                                                    line,
                                                    language,
                                                    inline_seg,
                                                    false,
                                                    &search_query,
                                                    case_sensitive,
                                                    active_key.as_deref(),
                                                    ctx_inner.mode,
                                                    &p_inner,
                                                    mono.clone(),
                                                ));
                                            }
                                        }
                                    }
                                }
                                DiffViewMode::Split => {
                                    let rows = this.cached_split_rows.clone();
                                    for ix in range {
                                        let Some(item) = rows.get(ix) else {
                                            continue;
                                        };
                                        match item {
                                            FlatSplitRow::Header {
                                                hunk_idx,
                                                header,
                                                line_count,
                                                is_collapsed,
                                            } => {
                                                let actions = diff_clone
                                                    .hunks
                                                    .get(*hunk_idx)
                                                    .map(|h| {
                                                        this.build_hunk_actions(
                                                            &diff_clone,
                                                            h,
                                                            *hunk_idx,
                                                            &ctx_inner,
                                                            &p_inner,
                                                            cx,
                                                        )
                                                    })
                                                    .unwrap_or_default();
                                                let hi = *hunk_idx;
                                                let entity = cx.entity().clone();
                                                out.push(render_hunk_header(
                                                    ElementId::Name(format!("diff-vhdr-s-{hi}").into()),
                                                    header,
                                                    *line_count,
                                                    *is_collapsed,
                                                    &p_inner,
                                                    mono.clone(),
                                                    actions,
                                                    move |_w, cx| {
                                                        entity.update(cx, |v, cx| v.toggle_hunk(hi, cx));
                                                    },
                                                ));
                                            }
                                            FlatSplitRow::Row { hunk_idx, row } => {
                                                out.push(render_split_row(
                                                    *hunk_idx,
                                                    row,
                                                    language,
                                                    false,
                                                    &search_query,
                                                    case_sensitive,
                                                    active_key.as_deref(),
                                                    ctx_inner.mode,
                                                    &p_inner,
                                                    mono.clone(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                            out
                        },
                    )
                    .track_scroll(&self.v_scroll)
                    .with_item_to_measure_index(safe_longest);

                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .bg(p.bg)
                        .when(view_mode == DiffViewMode::Split, |el| {
                            el.child(render_split_column_header(&p, mono_font.clone()))
                        })
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .size_full()
                                .child(vlist)
                                .scrollbar(&self.v_scroll, ScrollbarAxis::Both),
                        )
                        .into_any_element()
                }
            }
        } else {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.bg)
                .text_size(px(FONT_SIZE_BASE))
                .text_color(p.muted)
                .child("该文件没有可显示的文本差异")
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(p.bg)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            // 1. 顶部工具栏
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.border)
                    .flex_shrink_0()
                    // 左侧：文件路径面包屑 + 复制 + 状态 + +N/-N
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.0))
                            .child(
                                icons::icon(semantic::FILE_CODE)
                                    .size(px(15.0))
                                    .text_color(p.accent)
                                    .flex_shrink_0(),
                            )
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_baseline()
                                    .gap(px(2.0))
                                    .when(!dir_seg.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_SM))
                                                .text_color(p.muted)
                                                .truncate()
                                                .child(dir_seg),
                                        )
                                    })
                                    .child(
                                        div()
                                            .font_family(mono_font.clone())
                                            .text_size(px(FONT_SIZE_BASE))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.text)
                                            .flex_shrink_0()
                                            .child(file_name),
                                    )
                                    .when_some(ctx.old_path.clone(), |el, old| {
                                        el.child(
                                            div()
                                                .ml(px(6.0))
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(p.faint)
                                                .truncate()
                                                .child(format!("← {old}")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("diff-copy-path-btn")
                                    .p(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.hover))
                                    .tooltip(|w, cx| Tooltip::new("复制文件相对路径").build(w, cx))
                                    .on_click(cx.listener(move |this, _ev, window, cx| {
                                        this.copy_path(copy_target.clone(), window, cx);
                                    }))
                                    .child(if self.copied_path {
                                        h_flex()
                                            .gap(px(3.0))
                                            .text_size(px(FONT_SIZE_XS))
                                            .text_color(p.added)
                                            .child(icons::icon(semantic::CHECK).size(px(13.0)))
                                            .child("已复制")
                                            .into_any_element()
                                    } else {
                                        icons::icon(semantic::COPY)
                                            .size(px(13.0))
                                            .text_color(p.faint)
                                            .into_any_element()
                                    }),
                            )
                            .when_some(badge, |el, (code, label, fg, bg, border_c)| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .text_size(px(FONT_SIZE_XS))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .flex_shrink_0()
                                        .child(format!("{code} {label}")),
                                )
                            })
                            .when(is_workspace && !is_conflicted, |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(if ctx.is_staged { p.added_bg } else { p.elevated })
                                        .text_size(px(FONT_SIZE_XS))
                                        .text_color(if ctx.is_staged { p.added } else { p.muted })
                                        .flex_shrink_0()
                                        .child(if ctx.is_staged { "已暂存" } else { "工作区" }),
                                )
                            })
                            .when_some(ctx.diff.as_ref().filter(|d| !is_conflicted && !d.is_binary), |el, d| {
                                el.child(
                                    h_flex()
                                        .gap(px(6.0))
                                        .pl(px(2.0))
                                        .flex_shrink_0()
                                        .font_family(mono_font.clone())
                                        .text_size(px(FONT_SIZE_SM))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(div().text_color(p.added).child(format!("+{}", d.additions)))
                                        .child(div().text_color(p.deleted).child(format!("-{}", d.deletions))),
                                )
                            }),
                    )
                    // 右侧：Unified/Split 切换、自动换行、忽略空白、搜索、Workspace 文件级 Stage/Unstage
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .when(!is_conflicted, |el| {
                                el.child(
                                    h_flex()
                                        .p(px(2.0))
                                        .rounded(px(RADIUS_MD))
                                        .bg(p.bg)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(
                                            div()
                                                .id("diff-mode-unified")
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .cursor_pointer()
                                                .text_size(px(FONT_SIZE_SM))
                                                .bg(if diff_view_mode == DiffViewMode::Unified {
                                                    p.active
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if diff_view_mode == DiffViewMode::Unified {
                                                    p.text
                                                } else {
                                                    p.muted
                                                })
                                                .when(diff_view_mode == DiffViewMode::Unified, |s| {
                                                    s.font_weight(gpui::FontWeight::MEDIUM)
                                                })
                                                .tooltip(|w, cx| Tooltip::new("行内对比视图 (Unified)").build(w, cx))
                                                .on_click(cx.listener(|this, _ev, _w, cx| {
                                                    this.cache_diff_ptr = None;
                                                    this.state.update(cx, |s, cx| {
                                                        s.set_diff_view_mode(DiffViewMode::Unified, cx);
                                                    });
                                                }))
                                                .child(icons::icon(semantic::VIEW_UNIFIED).size(px(13.0)))
                                                .child("行内"),
                                        )
                                        .child(
                                            div()
                                                .id("diff-mode-split")
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .cursor_pointer()
                                                .text_size(px(FONT_SIZE_SM))
                                                .bg(if diff_view_mode == DiffViewMode::Split {
                                                    p.active
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if diff_view_mode == DiffViewMode::Split {
                                                    p.text
                                                } else {
                                                    p.muted
                                                })
                                                .when(diff_view_mode == DiffViewMode::Split, |s| {
                                                    s.font_weight(gpui::FontWeight::MEDIUM)
                                                })
                                                .tooltip(|w, cx| Tooltip::new("并排对比视图 (Split)").build(w, cx))
                                                .on_click(cx.listener(|this, _ev, _w, cx| {
                                                    this.cache_diff_ptr = None;
                                                    this.state.update(cx, |s, cx| {
                                                        s.set_diff_view_mode(DiffViewMode::Split, cx);
                                                    });
                                                }))
                                                .child(icons::icon(semantic::VIEW_SPLIT).size(px(13.0)))
                                                .child("并排"),
                                        ),
                                )
                                .child(
                                    Button::new("diff-word-wrap-btn")
                                        .outline()
                                        .xsmall()
                                        .bg(if word_wrap { p.select } else { p.bg })
                                        .icon(
                                            icons::icon(semantic::WRAP_TEXT)
                                                .size(px(13.0))
                                                .text_color(if word_wrap { p.accent } else { p.muted }),
                                        )
                                        .tooltip(if word_wrap {
                                            "关闭自动换行"
                                        } else {
                                            "开启自动换行"
                                        })
                                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                                            this.state.update(cx, |s, cx| {
                                                s.set_diff_word_wrap(!word_wrap, cx);
                                            });
                                        })),
                                )
                                .child(
                                    Button::new("diff-ignore-ws-btn")
                                        .outline()
                                        .xsmall()
                                        .bg(if ignore_whitespace { p.select } else { p.bg })
                                        .icon(
                                            icons::icon(semantic::SPACE)
                                                .size(px(13.0))
                                                .text_color(if ignore_whitespace {
                                                    p.accent
                                                } else {
                                                    p.muted
                                                }),
                                        )
                                        .label("忽略空白")
                                        .tooltip(if ignore_whitespace {
                                            "当前已忽略空白差异（点击恢复显示）"
                                        } else {
                                            "忽略行首尾及空白符变更"
                                        })
                                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                                            this.cache_diff_ptr = None;
                                            this.state.update(cx, |s, cx| {
                                                s.set_diff_ignore_whitespace(!ignore_whitespace, cx);
                                            });
                                        })),
                                )
                                .child(
                                    Button::new("diff-search-toggle-btn")
                                        .outline()
                                        .xsmall()
                                        .bg(if self.search_open { p.select } else { p.bg })
                                        .icon(
                                            icons::icon(semantic::SEARCH)
                                                .size(px(13.0))
                                                .text_color(if self.search_open {
                                                    p.accent
                                                } else {
                                                    p.muted
                                                }),
                                        )
                                        .tooltip("在差异中搜索 (Ctrl+F)")
                                        .on_click(cx.listener(|this, _ev, window, cx| {
                                            if this.search_open {
                                                this.close_search(window, cx);
                                            } else {
                                                this.open_search(window, cx);
                                            }
                                        })),
                                )
                            })
                            .when(is_workspace && !is_conflicted, |el| {
                                if is_staged {
                                    el.child(
                                        Button::new("diff-file-unstage-btn")
                                            .outline()
                                            .xsmall()
                                            .icon(
                                                icons::icon(semantic::MINUS)
                                                    .size(px(13.0))
                                                    .text_color(p.modified),
                                            )
                                            .label("取消暂存")
                                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                this.state.update(cx, |s, cx| {
                                                    s.unstage_files(vec![unstage_target.clone()], cx);
                                                });
                                            })),
                                    )
                                } else {
                                    el.child(
                                        Button::new("diff-file-stage-btn")
                                            .primary()
                                            .xsmall()
                                            .icon(icons::icon(semantic::PLUS).size(px(13.0)))
                                            .label("暂存文件")
                                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                this.state.update(cx, |s, cx| {
                                                    s.stage_files(vec![stage_target.clone()], cx);
                                                });
                                            })),
                                    )
                                }
                            }),
                    ),
            )
            // 2. 页内搜索条（Ctrl+F 唤起）
            .when(self.search_open && !is_conflicted, |el| {
                let count_label = if self.search_query.is_empty() {
                    "输入关键字".to_string()
                } else if match_count > 0 {
                    format!("{} / {match_count}", self.active_match_idx.min(match_count - 1) + 1)
                } else {
                    "0 项结果".to_string()
                };
                el.child(
                    h_flex()
                        .w_full()
                        .px(px(12.0))
                        .py(px(6.0))
                        .gap(px(8.0))
                        .bg(p.overlay)
                        .border_b_1()
                        .border_color(p.border)
                        .flex_shrink_0()
                        .child(
                            div()
                                .flex_1()
                                .max_w(px(360.0))
                                .min_w(px(160.0))
                                .child(
                                    Input::new(&self.search_input)
                                        .small()
                                        .prefix(
                                            icons::icon(semantic::SEARCH)
                                                .size(px(13.0))
                                                .text_color(p.faint),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("diff-search-case-btn")
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .cursor_pointer()
                                .font_family(mono_font.clone())
                                .text_size(px(FONT_SIZE_XS))
                                .bg(if self.search_case_sensitive { p.select } else { p.bg })
                                .border_color(if self.search_case_sensitive {
                                    p.accent.opacity(0.45)
                                } else {
                                    p.border
                                })
                                .text_color(if self.search_case_sensitive {
                                    p.accent
                                } else {
                                    p.muted
                                })
                                .when(self.search_case_sensitive, |s| {
                                    s.font_weight(gpui::FontWeight::SEMIBOLD)
                                })
                                .tooltip(|w, cx| Tooltip::new("区分大小写").build(w, cx))
                                .on_click(cx.listener(|this, _ev, window, cx| {
                                    this.search_case_sensitive = !this.search_case_sensitive;
                                    this.active_match_idx = 0;
                                    this.schedule_scroll_to_active_match(window, cx);
                                    cx.notify();
                                }))
                                .child("Aa"),
                        )
                        .child(
                            div()
                                .min_w(px(68.0))
                                .flex()
                                .justify_center()
                                .font_family(mono_font.clone())
                                .text_size(px(FONT_SIZE_SM))
                                .text_color(p.muted)
                                .child(count_label),
                        )
                        .child(
                            Button::new("diff-search-prev")
                                .ghost()
                                .xsmall()
                                .disabled(match_count == 0)
                                .icon(icons::icon(semantic::CHEVRON_UP).size(px(14.0)))
                                .tooltip("上一个匹配 (Shift+Enter)")
                                .on_click(cx.listener(|this, _ev, window, cx| {
                                    this.jump_search_match(-1, window, cx);
                                })),
                        )
                        .child(
                            Button::new("diff-search-next")
                                .ghost()
                                .xsmall()
                                .disabled(match_count == 0)
                                .icon(icons::icon(semantic::CHEVRON_DOWN).size(px(14.0)))
                                .tooltip("下一个匹配 (Enter)")
                                .on_click(cx.listener(|this, _ev, window, cx| {
                                    this.jump_search_match(1, window, cx);
                                })),
                        )
                        .child(
                            Button::new("diff-search-close")
                                .ghost()
                                .xsmall()
                                .icon(icons::icon(semantic::CLOSE).size(px(14.0)))
                                .tooltip("关闭搜索 (Esc)")
                                .on_click(cx.listener(|this, _ev, window, cx| {
                                    this.close_search(window, cx);
                                })),
                        ),
                )
            })
            // 3. 大 Diff 截断保护横幅
            .when_some(
                ctx.diff.as_ref().filter(|d| !is_conflicted && d.is_truncated),
                |el, d| {
                    let total = d.total_lines.max(loaded_lines);
                    el.child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .bg(p.modified_bg)
                            .border_b_1()
                            .border_color(p.modified.opacity(0.3))
                            .flex_shrink_0()
                            .child(
                                h_flex()
                                    .gap(px(8.0))
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.modified)
                                    .child(icons::icon(semantic::ALERT_TRIANGLE).size(px(15.0)).flex_shrink_0())
                                    .child(format!(
                                        "该文件差异较大，共 {total} 行，为保证界面流畅当前仅展示前 {loaded_lines} 行（已跳过按块操作）。"
                                    )),
                            )
                            .child(
                                Button::new("diff-force-load-full-btn")
                                    .outline()
                                    .xsmall()
                                    .label("仍要加载完整 Diff")
                                    .on_click(cx.listener(|this, _ev, _w, cx| {
                                        this.force_load_full(cx);
                                    })),
                            ),
                    )
                },
            )
            // 4. 主内容区域
            .child(body_el)
            .into_any_element()
    }
}
