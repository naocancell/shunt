//! VS Code 源代码管理风格工作区变动面板（1:1 复刻 `src/components/StatusPanel/StatusPanel.tsx`）
//!
//! 功能：
//! - 顶部工具栏：实时路径过滤、Tree/List 视图切换（持久化）、全部展开/折叠、快捷刷新
//! - 3 个可折叠手风琴分组：合并冲突（有冲突时置顶）/ 暂存的更改 / 更改（未暂存 + 未跟踪去重）
//! - 复用 `crate::utils::file_tree`（含 Compact Folders 单子目录压合、自然排序、目录递归路径提取）
//! - 单文件 / 目录 / 分组级 Stage / Unstage / Discard（Discard 必弹 AlertDialog 二次确认）
//! - 精确 M/A/D/R/C/U/! 单字母状态角标与文件扩展名图标配色
//! - 稳定 `.id(...)` 右键菜单：暂存 / 取消暂存 / 丢弃 / 复制相对路径 / 在资源管理器显示

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, FocusHandle, Hsla, KeyDownEvent,
    Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, Size, WindowExt,
    button::{Button, ButtonVariant, ButtonVariants},
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement,
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit_assets::IconName;
use shunt_core::{FileDeltaStatus, FileStatusItem};

use crate::icons::{self, semantic};
use crate::persistence::FileViewMode;
use crate::state::{ActiveView, GitAppState, NoticeKind, SelectedFileRef};
use crate::theme::{
    self, AppThemeMode, FONT_SIZE_BASE, FONT_SIZE_MICRO, FONT_SIZE_SM, FONT_SIZE_XS, GitPalette,
    RADIUS_SM, SCM_SECTION_HEIGHT, TREE_ROW_HEIGHT,
};
use crate::utils::file_tree::{
    BuildFileTreeOptions, FileTreeDirNode, FileTreeFileNode, FileTreeNode, build_file_tree,
    collect_all_dir_ids, collect_descendant_paths, filter_file_items, flatten_visible_tree,
    group_status_items, scm_item_key, split_file_path,
};

const INDENT_STEP: f32 = 14.0;
const BASE_PADDING: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScmSection {
    Conflicts,
    Staged,
    Changes,
}

impl ScmSection {
    fn key(self) -> &'static str {
        match self {
            Self::Conflicts => "conflicts",
            Self::Staged => "staged",
            Self::Changes => "changes",
        }
    }
}

/// 扁平化可见行快照（供键盘导航复用）
enum NavTarget {
    Dir { section: ScmSection, dir_id: String },
    File { section: ScmSection, item: FileStatusItem },
}

/// 返回文件状态角标元信息：`(单字母, 文案, 角标/文字色, 是否加删除线, 是否粗体)`
fn status_meta(status: FileDeltaStatus, p: &GitPalette) -> (&'static str, &'static str, Hsla, bool, bool) {
    match status {
        FileDeltaStatus::Added => ("A", "新增 (Added)", p.added, false, false),
        FileDeltaStatus::Untracked => ("U", "未跟踪 (Untracked)", p.added, false, false),
        FileDeltaStatus::Modified => ("M", "已修改 (Modified)", p.modified, false, false),
        FileDeltaStatus::Deleted => ("D", "已删除 (Deleted)", p.deleted, true, false),
        FileDeltaStatus::Renamed => ("R", "已重命名 (Renamed)", p.renamed, false, false),
        FileDeltaStatus::Copied => ("C", "已复制 (Copied)", p.renamed, false, false),
        FileDeltaStatus::Conflicted => ("!", "合并冲突 (Conflicted)", p.conflict, false, true),
    }
}

/// 按扩展名匹配文件图标
fn file_icon_name(file_name: &str) -> IconName {
    let parts = split_file_path(file_name);
    match parts.ext.as_str() {
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "rs" | "html" | "svg" => {
            semantic::FILE_CODE_ALT
        }
        "json" | "lock" => semantic::FILE_JSON,
        "css" | "scss" | "less" => semantic::FILE_TYPE,
        "md" | "txt" | "patch" => semantic::FILE_TEXT,
        "toml" | "yaml" | "yml" | "env" => semantic::SETTINGS,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" => semantic::FILE_IMAGE,
        _ => semantic::FILE,
    }
}

/// 将仓库根路径与相对路径拼接为平台原生绝对路径（供 `reveal_path` 使用）
fn resolve_abs_path(repo_path: Option<&str>, rel_path: &str) -> Option<PathBuf> {
    let root = repo_path?;
    let mut full = PathBuf::from(root);
    for seg in rel_path.replace('\\', "/").split('/') {
        if !seg.is_empty() && seg != "." {
            full.push(seg);
        }
    }
    Some(full)
}

/// 工作区变动面板视图
pub struct StatusPanelView {
    state: Entity<GitAppState>,
    filter_input: Entity<InputState>,
    focus_handle: FocusHandle,
    conflicts_open: bool,
    staged_open: bool,
    changes_open: bool,
    /// 按分组保存折叠目录 ID（避免同名目录在不同分组串扰）
    collapsed_conflicts: HashSet<String>,
    collapsed_staged: HashSet<String>,
    collapsed_changes: HashSet<String>,
    refreshing: bool,
    focused_row_id: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl StatusPanelView {
    /// 构造 `StatusPanelView`
    pub fn new(state: Entity<GitAppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("筛选更改文件…")
                .clean_on_escape()
        });

        let sub_state = cx.observe(&state, |this, state, cx| {
            if this.refreshing && !state.read(cx).loading {
                this.refreshing = false;
            }
            cx.notify();
        });

        let sub_filter = cx.subscribe(&filter_input, |_this, _input, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        Self {
            state,
            filter_input,
            focus_handle: cx.focus_handle(),
            conflicts_open: true,
            staged_open: true,
            changes_open: true,
            collapsed_conflicts: HashSet::new(),
            collapsed_staged: HashSet::new(),
            collapsed_changes: HashSet::new(),
            refreshing: false,
            focused_row_id: None,
            _subscriptions: vec![sub_state, sub_filter],
        }
    }

    fn collapsed_set_mut(&mut self, section: ScmSection) -> &mut HashSet<String> {
        match section {
            ScmSection::Conflicts => &mut self.collapsed_conflicts,
            ScmSection::Staged => &mut self.collapsed_staged,
            ScmSection::Changes => &mut self.collapsed_changes,
        }
    }

    fn collapsed_set(&self, section: ScmSection) -> &HashSet<String> {
        match section {
            ScmSection::Conflicts => &self.collapsed_conflicts,
            ScmSection::Staged => &self.collapsed_staged,
            ScmSection::Changes => &self.collapsed_changes,
        }
    }

    fn toggle_dir(&mut self, section: ScmSection, dir_id: String, cx: &mut Context<Self>) {
        let set = self.collapsed_set_mut(section);
        if !set.remove(&dir_id) {
            set.insert(dir_id);
        }
        cx.notify();
    }

    fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.conflicts_open = true;
        self.staged_open = true;
        self.changes_open = true;
        self.collapsed_conflicts.clear();
        self.collapsed_staged.clear();
        self.collapsed_changes.clear();
        cx.notify();
    }

    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        let grouped = {
            let s = self.state.read(cx);
            s.status.as_ref().map(group_status_items).unwrap_or_default()
        };
        let opts = BuildFileTreeOptions {
            compact_folders: true,
            filter: None,
        };
        self.collapsed_conflicts = collect_all_dir_ids(&build_file_tree(&grouped.conflicts, &opts))
            .into_iter()
            .collect();
        self.collapsed_staged = collect_all_dir_ids(&build_file_tree(&grouped.staged, &opts))
            .into_iter()
            .collect();
        self.collapsed_changes = collect_all_dir_ids(&build_file_tree(&grouped.changes, &opts))
            .into_iter()
            .collect();
        cx.notify();
    }

    fn select_conflict_file(&mut self, item: &FileStatusItem, cx: &mut Context<Self>) {
        let normalized = SelectedFileRef {
            path: item.path.clone(),
            old_path: item.old_path.clone(),
            status: FileDeltaStatus::Conflicted,
            is_staged: false,
        };
        self.state.update(cx, |s, cx| {
            s.select_file(Some(normalized), false, cx);
        });
    }

    fn select_normal_file(&mut self, item: &FileStatusItem, cx: &mut Context<Self>) {
        let sel = SelectedFileRef::from(item);
        self.state.update(cx, |s, cx| {
            s.select_file(Some(sel), false, cx);
        });
    }

    fn copy_rel_path(&self, path: &str, is_dir: bool, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
        let msg = format!("已复制{}相对路径：{path}", if is_dir { "目录" } else { "文件" });
        self.state.update(cx, |s, cx| {
            s.show_notice(NoticeKind::Info, msg, cx);
        });
    }

    fn reveal_in_explorer(&self, rel_path: &str, cx: &mut Context<Self>) {
        let repo_path = self.state.read(cx).repo_path.clone();
        if let Some(abs) = resolve_abs_path(repo_path.as_deref(), rel_path) {
            cx.reveal_path(&abs);
        }
    }

    /// 弹出丢弃更改高危二次确认 `AlertDialog`（展示待丢弃文件清单，最多展示 12 条）
    fn open_discard_dialog(
        &mut self,
        title: String,
        description: String,
        confirm_text: String,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let preview_lines = if paths.len() <= 12 {
            paths.iter().map(|p| format!("• {p}")).collect::<Vec<_>>().join("\n")
        } else {
            let mut lines: Vec<String> = paths.iter().take(12).map(|p| format!("• {p}")).collect();
            lines.push(format!("… 以及其余 {} 个文件", paths.len() - 12));
            lines.join("\n")
        };
        let full_desc = format!(
            "{description}\n\n{preview_lines}\n\n警告：此操作不可撤销，未暂存的修改或未跟踪文件将被永久清除。"
        );
        let state = self.state.clone();
        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let state = state.clone();
            let paths = paths.clone();
            alert
                .title(title.clone())
                .description(full_desc.clone())
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .cancel_text("取消")
                        .ok_text(confirm_text.clone())
                        .ok_variant(ButtonVariant::Danger),
                )
                .on_ok(move |_ev, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.discard_changes(paths.clone(), cx);
                    });
                    true
                })
        });
    }

    fn prompt_discard_file(&mut self, item: &FileStatusItem, window: &mut Window, cx: &mut Context<Self>) {
        let parts = split_file_path(&item.path);
        if item.status == FileDeltaStatus::Untracked {
            self.open_discard_dialog(
                "删除未跟踪的新文件？".to_string(),
                format!(
                    "确定要永久删除未跟踪文件 \"{}\" 吗？该文件尚未纳入 Git 跟踪，删除后将从磁盘永久移除。",
                    parts.file_name
                ),
                "确认永久删除".to_string(),
                vec![item.path.clone()],
                window,
                cx,
            );
        } else {
            self.open_discard_dialog(
                "放弃文件更改？".to_string(),
                format!(
                    "确定要放弃对 \"{}\" 的所有未暂存修改吗？该文件将恢复到暂存区或 HEAD 版本。",
                    parts.file_name
                ),
                "确认永久丢弃".to_string(),
                vec![item.path.clone()],
                window,
                cx,
            );
        }
    }

    fn prompt_discard_dir(&mut self, dir_path: &str, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let count = paths.len();
        self.open_discard_dialog(
            "放弃文件夹下所有更改？".to_string(),
            format!(
                "确定要放弃目录 \"{dir_path}\" 下全部 {count} 个文件的未暂存修改（含永久删除该目录下的未跟踪新文件）吗？"
            ),
            "确认永久丢弃".to_string(),
            paths,
            window,
            cx,
        );
    }

    fn prompt_discard_all_changes(&mut self, changes: &[FileStatusItem], window: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<String> = changes.iter().map(|i| i.path.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let untracked_count = changes
            .iter()
            .filter(|i| i.status == FileDeltaStatus::Untracked)
            .count();
        let extra = if untracked_count > 0 {
            format!("（其中包含 {untracked_count} 个未跟踪新文件将被从磁盘永久删除）")
        } else {
            String::new()
        };
        self.open_discard_dialog(
            "放弃全部更改？".to_string(),
            format!("确定要放弃工作区全部 {} 个未暂存更改吗？{extra}", paths.len()),
            "确认永久丢弃".to_string(),
            paths,
            window,
            cx,
        );
    }

    /// 暂存「更改」分组全部文件（存在冲突时仅暂存非冲突文件，防止误标冲突已解决）
    fn stage_all_changes(&self, changes: &[FileStatusItem], has_conflicts: bool, cx: &mut Context<Self>) {
        if changes.is_empty() {
            return;
        }
        if has_conflicts {
            let paths: Vec<String> = changes.iter().map(|i| i.path.clone()).collect();
            self.state.update(cx, |s, cx| {
                s.stage_files(paths, cx);
            });
        } else {
            self.state.update(cx, |s, cx| {
                s.stage_all(cx);
            });
        }
    }

    /// 构建可键盘导航的平铺行序列
    fn build_nav_list(&self, filter: &str, view_mode: FileViewMode, cx: &App) -> Vec<(String, NavTarget)> {
        let Some(status) = self.state.read(cx).status.as_ref() else {
            return Vec::new();
        };
        let grouped = group_status_items(status);
        let has_filter = !filter.trim().is_empty();
        let empty_set = HashSet::new();
        let mut out = Vec::new();

        let sections = [
            (ScmSection::Conflicts, self.conflicts_open, &grouped.conflicts),
            (ScmSection::Staged, self.staged_open, &grouped.staged),
            (ScmSection::Changes, self.changes_open, &grouped.changes),
        ];

        for (section, is_open, items) in sections {
            if !is_open || items.is_empty() {
                continue;
            }
            if view_mode == FileViewMode::Tree {
                let tree = build_file_tree(
                    items,
                    &BuildFileTreeOptions {
                        compact_folders: true,
                        filter: if has_filter { Some(filter.to_string()) } else { None },
                    },
                );
                let collapsed = if has_filter { &empty_set } else { self.collapsed_set(section) };
                for node in flatten_visible_tree(&tree, collapsed) {
                    match node {
                        FileTreeNode::Dir(d) => out.push((
                            format!("{}:{}", section.key(), d.id),
                            NavTarget::Dir {
                                section,
                                dir_id: d.id.clone(),
                            },
                        )),
                        FileTreeNode::File(f) => out.push((
                            format!("{}:{}", section.key(), f.id),
                            NavTarget::File {
                                section,
                                item: f.item.clone(),
                            },
                        )),
                    }
                }
            } else {
                for item in filter_file_items(items, Some(filter)) {
                    let key = format!("list:{}:{}", section.key(), scm_item_key(&item));
                    out.push((key, NavTarget::File { section, item }));
                }
            }
        }
        out
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let (view_mode, selected_key) = {
            let s = self.state.read(cx);
            let sel = s.selected_file.as_ref().map(|f| scm_item_key(&f.to_status_item()));
            (s.file_view_mode, sel)
        };
        let filter = self.filter_input.read(cx).value().to_string();
        let nav = self.build_nav_list(&filter, view_mode, cx);
        if nav.is_empty() {
            return;
        }

        let current_idx = nav.iter().position(|(row_id, target)| {
            if self.focused_row_id.as_deref() == Some(row_id.as_str()) {
                return true;
            }
            if let NavTarget::File { item, .. } = target
                && selected_key.as_deref() == Some(scm_item_key(item).as_str())
            {
                return true;
            }
            false
        });

        match key {
            "down" => {
                let next_idx = match current_idx {
                    Some(i) if i + 1 < nav.len() => i + 1,
                    _ => 0,
                };
                self.activate_nav_index(&nav, next_idx, cx);
            }
            "up" => {
                let next_idx = match current_idx {
                    Some(i) if i > 0 => i - 1,
                    _ => nav.len() - 1,
                };
                self.activate_nav_index(&nav, next_idx, cx);
            }
            "right" => {
                if let Some(idx) = current_idx
                    && let (_, NavTarget::Dir { section, dir_id }) = &nav[idx]
                    && self.collapsed_set(*section).contains(dir_id)
                {
                    self.toggle_dir(*section, dir_id.clone(), cx);
                }
            }
            "left" => {
                if let Some(idx) = current_idx
                    && let (_, NavTarget::Dir { section, dir_id }) = &nav[idx]
                    && !self.collapsed_set(*section).contains(dir_id)
                {
                    self.toggle_dir(*section, dir_id.clone(), cx);
                }
            }
            "enter" | "space" => {
                if let Some(idx) = current_idx {
                    match &nav[idx].1 {
                        NavTarget::Dir { section, dir_id } => {
                            self.toggle_dir(*section, dir_id.clone(), cx);
                        }
                        NavTarget::File { section, item } => {
                            if *section == ScmSection::Conflicts {
                                self.select_conflict_file(item, cx);
                            } else {
                                self.select_normal_file(item, cx);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn activate_nav_index(&mut self, nav: &[(String, NavTarget)], idx: usize, cx: &mut Context<Self>) {
        let (row_id, target) = &nav[idx];
        self.focused_row_id = Some(row_id.clone());
        if let NavTarget::File { section, item } = target {
            if *section == ScmSection::Conflicts {
                self.select_conflict_file(item, cx);
            } else {
                self.select_normal_file(item, cx);
            }
        } else {
            cx.notify();
        }
    }

    /// 渲染手风琴分组头（26px 高）
    fn render_section_header(
        &self,
        id: &'static str,
        title: &'static str,
        total_count: usize,
        filtered_count: usize,
        has_filter: bool,
        open: bool,
        section: ScmSection,
        p: &GitPalette,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let badge_label = if has_filter && filtered_count != total_count {
            format!("{filtered_count}/{total_count}")
        } else {
            total_count.to_string()
        };

        let (bg, hover_bg, fg, badge_bg, badge_fg) = match section {
            ScmSection::Conflicts => (
                p.conflict_bg.opacity(0.75),
                p.conflict_bg,
                p.conflict,
                p.conflict,
                gpui::rgb(0xFFFFFF).into(),
            ),
            ScmSection::Staged => (
                p.panel,
                p.hover,
                p.muted,
                if total_count > 0 { p.added_bg } else { p.elevated },
                if total_count > 0 { p.added } else { p.muted },
            ),
            ScmSection::Changes => (p.panel, p.hover, p.muted, p.elevated, p.muted),
        };

        let group_name = format!("scm-header-{id}");

        div()
            .id(id)
            .group(group_name.clone())
            .w_full()
            .h(px(SCM_SECTION_HEIGHT))
            .px(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .bg(bg)
            .cursor_pointer()
            .when(section == ScmSection::Conflicts, |el| {
                el.border_t_1().border_b_1().border_color(p.conflict.opacity(0.30))
            })
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                match section {
                    ScmSection::Conflicts => this.conflicts_open = !this.conflicts_open,
                    ScmSection::Staged => this.staged_open = !this.staged_open,
                    ScmSection::Changes => this.changes_open = !this.changes_open,
                }
                cx.notify();
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .text_color(fg)
                    .child(
                        icons::icon(if open {
                            semantic::CHEVRON_DOWN
                        } else {
                            semantic::CHEVRON_RIGHT
                        })
                        .size(px(14.0))
                        .flex_shrink_0(),
                    )
                    .when(section == ScmSection::Conflicts, |el| {
                        el.child(
                            icons::icon(semantic::ALERT_TRIANGLE)
                                .size(px(13.0))
                                .text_color(p.conflict)
                                .flex_shrink_0(),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .when(total_count > 0 && !actions.is_empty(), |el| {
                        el.child(
                            h_flex()
                                .gap(px(2.0))
                                .opacity(0.0)
                                .group_hover(group_name, |s| s.opacity(1.0))
                                .children(actions),
                        )
                    })
                    .child(
                        div()
                            .min_w(px(18.0))
                            .h(px(16.0))
                            .px(px(5.0))
                            .rounded_full()
                            .bg(badge_bg)
                            .text_color(badge_fg)
                            .text_size(px(FONT_SIZE_MICRO))
                            .font_family(cx.theme().mono_font_family.clone())
                            .font_weight(if section == ScmSection::Conflicts || (section == ScmSection::Staged && total_count > 0) {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(badge_label),
                    ),
            )
    }

    /// 渲染单个分组下的树或列表节点
    fn render_section_body(
        &self,
        section: ScmSection,
        items: &[FileStatusItem],
        view_mode: FileViewMode,
        filter: &str,
        selected_key: Option<&str>,
        mode: AppThemeMode,
        p: &GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_filter = !filter.trim().is_empty();
        let empty_text = match section {
            ScmSection::Conflicts => "没有匹配的冲突文件",
            ScmSection::Staged => "没有匹配的已暂存文件",
            ScmSection::Changes => "没有匹配的未暂存更改",
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        if view_mode == FileViewMode::Tree {
            let tree = build_file_tree(
                items,
                &BuildFileTreeOptions {
                    compact_folders: true,
                    filter: if has_filter { Some(filter.to_string()) } else { None },
                },
            );
            let empty_set = HashSet::new();
            let collapsed = if has_filter { &empty_set } else { self.collapsed_set(section) };
            for node in flatten_visible_tree(&tree, collapsed) {
                match node {
                    FileTreeNode::Dir(dir) => {
                        rows.push(self.render_dir_row(section, dir, collapsed.contains(&dir.id), p, cx));
                    }
                    FileTreeNode::File(file) => {
                        rows.push(self.render_file_row(
                            section,
                            file,
                            view_mode,
                            selected_key,
                            mode,
                            p,
                            cx,
                        ));
                    }
                }
            }
        } else {
            for item in filter_file_items(items, Some(filter)) {
                let parts = split_file_path(&item.path);
                let file_node = FileTreeFileNode {
                    id: format!("list:{}:{}", section.key(), scm_item_key(&item)),
                    name: parts.file_name,
                    dir_path: parts.dir_path,
                    full_path: item.path.clone(),
                    item,
                    depth: 0,
                };
                rows.push(self.render_file_row(
                    section,
                    &file_node,
                    view_mode,
                    selected_key,
                    mode,
                    p,
                    cx,
                ));
            }
        }

        if rows.is_empty() {
            return div()
                .px(px(12.0))
                .py(px(6.0))
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.faint)
                .child(empty_text)
                .into_any_element();
        }

        v_flex().w_full().children(rows).into_any_element()
    }

    /// 渲染树缩进竖导引线
    fn render_indent_guides(&self, depth: usize, view_mode: FileViewMode, p: &GitPalette) -> Vec<AnyElement> {
        if view_mode != FileViewMode::Tree || depth == 0 {
            return Vec::new();
        }
        (0..depth)
            .map(|level| {
                let left = BASE_PADDING + level as f32 * INDENT_STEP + 6.0;
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(left))
                    .w(px(1.0))
                    .bg(p.border_muted.opacity(0.85))
                    .into_any_element()
            })
            .collect()
    }

    /// 渲染目录节点行（含悬浮批量操作与稳定 ID 右键菜单）
    fn render_dir_row(
        &self,
        section: ScmSection,
        dir: &FileTreeDirNode<FileStatusItem>,
        is_collapsed: bool,
        p: &GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dir_id = dir.id.clone();
        let row_key = format!("{}:{}", section.key(), dir.id);
        let group_name = format!("scm-dir-{}", row_key);
        let full_path = dir.full_path.clone();
        let desc_paths = collect_descendant_paths(dir);
        let count = dir.file_count;
        let is_focused = self.focused_row_id.as_deref() == Some(row_key.as_str());
        let padding_left = BASE_PADDING + dir.depth as f32 * INDENT_STEP;
        let tip_text = format!("{full_path}（{count} 个变更文件）");

        let mut hover_actions: Vec<AnyElement> = Vec::new();
        match section {
            ScmSection::Conflicts => {
                let paths = desc_paths.clone();
                let id_str = format!("dir-resolve-{row_key}");
                hover_actions.push(
                    div()
                        .id(ElementId::Name(id_str.into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(|w, cx| Tooltip::new("标记此目录下冲突为已解决并暂存").build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let paths = paths.clone();
                            this.state.update(cx, |s, cx| s.stage_files(paths, cx));
                        }))
                        .child(icons::icon(semantic::CHECK).size(px(13.0)).text_color(p.added))
                        .into_any_element(),
                );
            }
            ScmSection::Staged => {
                let paths = desc_paths.clone();
                let id_str = format!("dir-unstage-{row_key}");
                hover_actions.push(
                    div()
                        .id(ElementId::Name(id_str.into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(move |w, cx| Tooltip::new(format!("取消暂存此目录下 {count} 个文件")).build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let paths = paths.clone();
                            this.state.update(cx, |s, cx| s.unstage_files(paths, cx));
                        }))
                        .child(icons::icon(semantic::MINUS).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
            }
            ScmSection::Changes => {
                let paths_discard = desc_paths.clone();
                let dir_path_discard = full_path.clone();
                let paths_stage = desc_paths.clone();
                let discard_id = format!("dir-discard-{row_key}");
                let stage_id = format!("dir-stage-{row_key}");
                hover_actions.push(
                    div()
                        .id(ElementId::Name(discard_id.into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.deleted_bg))
                        .tooltip(move |w, cx| Tooltip::new(format!("放弃此目录下 {count} 个文件更改（需二次确认）")).build(w, cx))
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.prompt_discard_dir(&dir_path_discard, paths_discard.clone(), window, cx);
                        }))
                        .child(icons::icon(semantic::ROTATE_CCW).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
                hover_actions.push(
                    div()
                        .id(ElementId::Name(stage_id.into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(move |w, cx| Tooltip::new(format!("暂存此目录下 {count} 个文件")).build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let paths = paths_stage.clone();
                            this.state.update(cx, |s, cx| s.stage_files(paths, cx));
                        }))
                        .child(icons::icon(semantic::PLUS).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
            }
        }

        let entity = cx.entity().clone();
        let menu_paths = desc_paths.clone();
        let menu_dir_path = full_path.clone();

        div()
            .id(ElementId::Name(format!("scm-dir-row-{row_key}").into()))
            .group(group_name.clone())
            .relative()
            .w_full()
            .h(px(TREE_ROW_HEIGHT))
            .pl(px(padding_left))
            .pr(px(8.0))
            .flex()
            .items_center()
            .cursor_pointer()
            .bg(if is_focused { p.hover } else { gpui::transparent_black() })
            .hover(|s| s.bg(p.hover))
            .tooltip(move |w, cx| Tooltip::new(tip_text.clone()).build(w, cx))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                this.focused_row_id = Some(row_key.clone());
                this.toggle_dir(section, dir_id.clone(), cx);
            }))
            .context_menu(move |menu: PopupMenu, _window, _cx| {
                let entity_action = entity.clone();
                let entity_discard = entity.clone();
                let entity_copy = entity.clone();
                let entity_reveal = entity.clone();
                let p_action = menu_paths.clone();
                let p_discard = menu_paths.clone();
                let dp_discard = menu_dir_path.clone();
                let dp_copy = menu_dir_path.clone();
                let dp_reveal = menu_dir_path.clone();

                let menu = match section {
                    ScmSection::Conflicts => menu.item(
                        PopupMenuItem::new(format!("标记此文件夹下冲突为已解决并暂存 ({count})"))
                            .icon(semantic::CHECK)
                            .disabled(count == 0)
                            .on_click(move |_ev, _w, cx| {
                                entity_action.update(cx, |this, cx| {
                                    this.state.update(cx, |s, cx| s.stage_files(p_action.clone(), cx));
                                });
                            }),
                    ),
                    ScmSection::Staged => menu.item(
                        PopupMenuItem::new(format!("取消暂存此文件夹下所有更改 ({count})"))
                            .icon(semantic::MINUS)
                            .disabled(count == 0)
                            .on_click(move |_ev, _w, cx| {
                                entity_action.update(cx, |this, cx| {
                                    this.state.update(cx, |s, cx| s.unstage_files(p_action.clone(), cx));
                                });
                            }),
                    ),
                    ScmSection::Changes => menu
                        .item(
                            PopupMenuItem::new(format!("暂存此文件夹下所有更改 ({count})"))
                                .icon(semantic::PLUS)
                                .disabled(count == 0)
                                .on_click(move |_ev, _w, cx| {
                                    entity_action.update(cx, |this, cx| {
                                        this.state.update(cx, |s, cx| s.stage_files(p_action.clone(), cx));
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(format!("放弃此文件夹下所有更改 ({count})…"))
                                .icon(semantic::ROTATE_CCW)
                                .danger()
                                .disabled(count == 0)
                                .on_click(move |_ev, window, cx| {
                                    entity_discard.update(cx, |this, cx| {
                                        this.prompt_discard_dir(&dp_discard, p_discard.clone(), window, cx);
                                    });
                                }),
                        ),
                };

                menu.separator()
                    .item(
                        PopupMenuItem::new("复制目录路径")
                            .icon(semantic::COPY)
                            .on_click(move |_ev, _w, cx| {
                                entity_copy.update(cx, |this, cx| {
                                    this.copy_rel_path(&dp_copy, true, cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("在资源管理器中显示")
                            .icon(semantic::FOLDER_OPEN)
                            .on_click(move |_ev, _w, cx| {
                                entity_reveal.update(cx, |this, cx| {
                                    this.reveal_in_explorer(&dp_reveal, cx);
                                });
                            }),
                    )
            })
            .children(self.render_indent_guides(dir.depth, FileViewMode::Tree, p))
            .child(
                icons::icon(if is_collapsed {
                    semantic::CHEVRON_RIGHT
                } else {
                    semantic::CHEVRON_DOWN
                })
                .size(px(14.0))
                .text_color(p.muted)
                .mr(px(2.0))
                .flex_shrink_0(),
            )
            .child(
                icons::icon(if is_collapsed {
                    semantic::FOLDER
                } else {
                    semantic::FOLDER_OPEN
                })
                .size(px(14.0))
                .text_color(if is_collapsed { p.muted } else { p.accent.opacity(0.85) })
                .mr(px(6.0))
                .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(FONT_SIZE_BASE))
                    .text_color(p.text.opacity(0.9))
                    .truncate()
                    .child(dir.name.clone()),
            )
            .when(!hover_actions.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap(px(2.0))
                        .ml(px(4.0))
                        .flex_shrink_0()
                        .opacity(0.0)
                        .group_hover(group_name, |s| s.opacity(1.0))
                        .children(hover_actions),
                )
            })
            .child(
                div()
                    .ml(px(6.0))
                    .min_w(px(16.0))
                    .text_size(px(FONT_SIZE_XS))
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(p.faint)
                    .flex()
                    .justify_end()
                    .flex_shrink_0()
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    /// 渲染文件节点行（含状态角标、悬浮按钮与稳定 ID 右键菜单）
    fn render_file_row(
        &self,
        section: ScmSection,
        file: &FileTreeFileNode<FileStatusItem>,
        view_mode: FileViewMode,
        selected_key: Option<&str>,
        mode: AppThemeMode,
        p: &GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = file.item.clone();
        let item_key = scm_item_key(&item);
        let row_key = if view_mode == FileViewMode::Tree {
            format!("{}:{}", section.key(), file.id)
        } else {
            file.id.clone()
        };
        let is_selected = selected_key == Some(item_key.as_str());
        let is_focused = self.focused_row_id.as_deref() == Some(row_key.as_str());
        let group_name = format!("scm-file-{}", row_key);

        let (badge_letter, badge_title, status_color, strike, bold_badge) = status_meta(item.status, p);
        let icon_name = file_icon_name(&file.name);
        let icon_color = theme::file_ext_color(&item.path, mode);

        let padding_left = if view_mode == FileViewMode::Tree {
            BASE_PADDING + file.depth as f32 * INDENT_STEP + 16.0
        } else {
            12.0
        };

        let tooltip_text = match &item.old_path {
            Some(old) => format!("{old} → {} ({badge_title})", item.path),
            None => format!("{} ({badge_title})", item.path),
        };

        let mut hover_actions: Vec<AnyElement> = Vec::new();
        match section {
            ScmSection::Conflicts => {
                let it_open = item.clone();
                let it_stage = item.clone();
                hover_actions.push(
                    div()
                        .id(ElementId::Name(format!("file-merge-{row_key}").into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(|w, cx| Tooltip::new("打开三方冲突解决视图").build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            this.select_conflict_file(&it_open, cx);
                        }))
                        .child(icons::icon(semantic::GIT_MERGE).size(px(13.0)).text_color(p.conflict))
                        .into_any_element(),
                );
                hover_actions.push(
                    div()
                        .id(ElementId::Name(format!("file-resolve-{row_key}").into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(|w, cx| Tooltip::new("标记为已解决并暂存").build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let pth = it_stage.path.clone();
                            this.state.update(cx, |s, cx| s.stage_files(vec![pth], cx));
                        }))
                        .child(icons::icon(semantic::CHECK).size(px(13.0)).text_color(p.added))
                        .into_any_element(),
                );
            }
            ScmSection::Staged => {
                let path = item.path.clone();
                hover_actions.push(
                    div()
                        .id(ElementId::Name(format!("file-unstage-{row_key}").into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(|w, cx| Tooltip::new("取消暂存更改").build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let pth = path.clone();
                            this.state.update(cx, |s, cx| s.unstage_files(vec![pth], cx));
                        }))
                        .child(icons::icon(semantic::MINUS).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
            }
            ScmSection::Changes => {
                let it_discard = item.clone();
                let path_stage = item.path.clone();
                let tip_discard = if item.status == FileDeltaStatus::Untracked {
                    "永久删除此未跟踪文件（需二次确认）"
                } else {
                    "放弃更改（需二次确认）"
                };
                hover_actions.push(
                    div()
                        .id(ElementId::Name(format!("file-discard-{row_key}").into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.deleted_bg))
                        .tooltip(move |w, cx| Tooltip::new(tip_discard).build(w, cx))
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.prompt_discard_file(&it_discard, window, cx);
                        }))
                        .child(icons::icon(semantic::ROTATE_CCW).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
                hover_actions.push(
                    div()
                        .id(ElementId::Name(format!("file-stage-{row_key}").into()))
                        .p(px(2.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.active))
                        .tooltip(|w, cx| Tooltip::new("暂存更改").build(w, cx))
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            cx.stop_propagation();
                            let pth = path_stage.clone();
                            this.state.update(cx, |s, cx| s.stage_files(vec![pth], cx));
                        }))
                        .child(icons::icon(semantic::PLUS).size(px(13.0)).text_color(p.muted))
                        .into_any_element(),
                );
            }
        }

        let item_click = item.clone();
        let row_key_click = row_key.clone();
        let entity = cx.entity().clone();
        let item_menu = item.clone();

        div()
            .id(ElementId::Name(format!("scm-file-row-{row_key}").into()))
            .group(group_name.clone())
            .relative()
            .w_full()
            .h(px(TREE_ROW_HEIGHT))
            .pl(px(padding_left))
            .pr(px(8.0))
            .flex()
            .items_center()
            .cursor_pointer()
            .bg(if is_selected {
                p.select
            } else if is_focused {
                p.hover
            } else {
                gpui::transparent_black()
            })
            .hover(move |s| s.bg(if is_selected { p.select_hover } else { p.hover }))
            .tooltip(move |w, cx| Tooltip::new(tooltip_text.clone()).build(w, cx))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                this.focused_row_id = Some(row_key_click.clone());
                if section == ScmSection::Conflicts {
                    this.select_conflict_file(&item_click, cx);
                } else {
                    this.select_normal_file(&item_click, cx);
                }
            }))
            .context_menu(move |menu: PopupMenu, _window, _cx| {
                let e_view = entity.clone();
                let e_act = entity.clone();
                let e_disc = entity.clone();
                let e_copy = entity.clone();
                let e_rev = entity.clone();
                let it_view = item_menu.clone();
                let it_act = item_menu.clone();
                let it_disc = item_menu.clone();
                let path_copy = item_menu.path.clone();
                let path_rev = item_menu.path.clone();

                let menu = match section {
                    ScmSection::Conflicts => menu
                        .item(
                            PopupMenuItem::new("打开冲突对比视图")
                                .icon(semantic::GIT_MERGE)
                                .on_click(move |_ev, _w, cx| {
                                    e_view.update(cx, |this, cx| {
                                        this.select_conflict_file(&it_view, cx);
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("标记为已解决并暂存")
                                .icon(semantic::CHECK)
                                .on_click(move |_ev, _w, cx| {
                                    let pth = it_act.path.clone();
                                    e_act.update(cx, |this, cx| {
                                        this.state.update(cx, |s, cx| s.stage_files(vec![pth], cx));
                                    });
                                }),
                        ),
                    ScmSection::Staged => menu
                        .item(
                            PopupMenuItem::new("查看差异")
                                .icon(semantic::FILE_DIFF)
                                .on_click(move |_ev, _w, cx| {
                                    e_view.update(cx, |this, cx| {
                                        this.select_normal_file(&it_view, cx);
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("取消暂存更改")
                                .icon(semantic::MINUS)
                                .on_click(move |_ev, _w, cx| {
                                    let pth = it_act.path.clone();
                                    e_act.update(cx, |this, cx| {
                                        this.state.update(cx, |s, cx| s.unstage_files(vec![pth], cx));
                                    });
                                }),
                        ),
                    ScmSection::Changes => {
                        let is_untracked = it_disc.status == FileDeltaStatus::Untracked;
                        menu.item(
                            PopupMenuItem::new("查看差异")
                                .icon(semantic::FILE_DIFF)
                                .on_click(move |_ev, _w, cx| {
                                    e_view.update(cx, |this, cx| {
                                        this.select_normal_file(&it_view, cx);
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("暂存更改")
                                .icon(semantic::PLUS)
                                .on_click(move |_ev, _w, cx| {
                                    let pth = it_act.path.clone();
                                    e_act.update(cx, |this, cx| {
                                        this.state.update(cx, |s, cx| s.stage_files(vec![pth], cx));
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(if is_untracked {
                                "永久删除文件…"
                            } else {
                                "放弃更改…"
                            })
                            .icon(if is_untracked {
                                semantic::TRASH
                            } else {
                                semantic::ROTATE_CCW
                            })
                            .danger()
                            .on_click(move |_ev, window, cx| {
                                e_disc.update(cx, |this, cx| {
                                    this.prompt_discard_file(&it_disc, window, cx);
                                });
                            }),
                        )
                    }
                };

                menu.separator()
                    .item(
                        PopupMenuItem::new("复制相对路径")
                            .icon(semantic::COPY)
                            .on_click(move |_ev, _w, cx| {
                                e_copy.update(cx, |this, cx| {
                                    this.copy_rel_path(&path_copy, false, cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("在资源管理器中显示")
                            .icon(semantic::FOLDER_OPEN)
                            .on_click(move |_ev, _w, cx| {
                                e_rev.update(cx, |this, cx| {
                                    this.reveal_in_explorer(&path_rev, cx);
                                });
                            }),
                    )
            })
            .children(self.render_indent_guides(file.depth, view_mode, p))
            // 选中行左侧 2px accent-em 指示条
            .when(is_selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.0))
                        .bg(p.accent_em),
                )
            })
            // 扩展名图标
            .child(
                icons::icon(icon_name)
                    .size(px(14.0))
                    .text_color(icon_color)
                    .mr(px(6.0))
                    .flex_shrink_0(),
            )
            // 文件名（+ List 模式下父目录路径）
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_BASE))
                            .text_color(if is_selected { p.text } else { status_color })
                            .when(is_selected || bold_badge, |el| el.font_weight(gpui::FontWeight::MEDIUM))
                            .when(strike && !is_selected, |el| el.line_through().opacity(0.85))
                            .truncate()
                            .child(file.name.clone()),
                    )
                    .when(view_mode == FileViewMode::List && !file.dir_path.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(FONT_SIZE_XS))
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(p.faint)
                                .truncate()
                                .child(file.dir_path.clone()),
                        )
                    }),
            )
            // 悬浮操作按钮（固定位于最右状态角标左侧）
            .when(!hover_actions.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap(px(2.0))
                        .ml(px(4.0))
                        .flex_shrink_0()
                        .opacity(0.0)
                        .group_hover(group_name, |s| s.opacity(1.0))
                        .children(hover_actions),
                )
            })
            // 固定 16px 宽右对齐状态角标 M/A/D/R/C/U/!
            .child(
                div()
                    .ml(px(6.0))
                    .w(px(16.0))
                    .flex()
                    .justify_end()
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(FONT_SIZE_XS))
                    .font_weight(if bold_badge {
                        gpui::FontWeight::BOLD
                    } else {
                        gpui::FontWeight::SEMIBOLD
                    })
                    .text_color(status_color)
                    .child(badge_letter),
            )
            .into_any_element()
    }
}

impl Render for StatusPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mode, view_mode, grouped, selected_key) = {
            let s = self.state.read(cx);
            let grouped = s.status.as_ref().map(group_status_items).unwrap_or_default();
            let sel = s
                .selected_file
                .as_ref()
                .map(|f| scm_item_key(&f.to_status_item()));
            (s.theme, s.file_view_mode, grouped, sel)
        };
        let p = theme::palette(mode);
        let filter = self.filter_input.read(cx).value().to_string();
        let trimmed_filter = filter.trim().to_string();
        let has_filter = !trimmed_filter.is_empty();

        let filtered_conflicts = if has_filter {
            filter_file_items(&grouped.conflicts, Some(&trimmed_filter)).len()
        } else {
            grouped.conflicts.len()
        };
        let filtered_staged = if has_filter {
            filter_file_items(&grouped.staged, Some(&trimmed_filter)).len()
        } else {
            grouped.staged.len()
        };
        let filtered_changes = if has_filter {
            filter_file_items(&grouped.changes, Some(&trimmed_filter)).len()
        } else {
            grouped.changes.len()
        };

        let total_files = grouped.conflicts.len() + grouped.staged.len() + grouped.changes.len();
        let total_filtered = filtered_conflicts + filtered_staged + filtered_changes;
        let is_clean = total_files == 0;
        let has_conflicts = !grouped.conflicts.is_empty();

        let conflict_paths_all: Vec<String> = grouped.conflicts.iter().map(|i| i.path.clone()).collect();
        let changes_for_stage = grouped.changes.clone();
        let changes_for_discard = grouped.changes.clone();

        v_flex()
            .size_full()
            .min_h_0()
            .bg(p.panel)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            // 顶部工具栏
            .child(
                h_flex()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.filter_input)
                                    .small()
                                    .cleanable(true)
                                    .prefix(
                                        icons::icon(semantic::SEARCH)
                                            .size(px(13.0))
                                            .text_color(p.faint),
                                    ),
                            ),
                    )
                    // Tree / List 切换
                    .child(
                        Button::new("scm-toggle-view-mode")
                            .ghost()
                            .xsmall()
                            .bg(if view_mode == FileViewMode::Tree {
                                p.select
                            } else {
                                gpui::transparent_black()
                            })
                            .icon(
                                icons::icon(if view_mode == FileViewMode::Tree {
                                    semantic::VIEW_TREE
                                } else {
                                    semantic::VIEW_LIST
                                })
                                .size(px(14.0))
                                .text_color(if view_mode == FileViewMode::Tree {
                                    p.accent
                                } else {
                                    p.muted
                                }),
                            )
                            .tooltip(if view_mode == FileViewMode::Tree {
                                "当前为目录树视图，点击切换为扁平列表视图"
                            } else {
                                "当前为扁平列表视图，点击切换为目录树视图"
                            })
                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                let next = if view_mode == FileViewMode::Tree {
                                    FileViewMode::List
                                } else {
                                    FileViewMode::Tree
                                };
                                this.state.update(cx, |s, cx| s.set_file_view_mode(next, cx));
                            })),
                    )
                    // 全部展开
                    .child(
                        Button::new("scm-expand-all")
                            .ghost()
                            .xsmall()
                            .disabled(view_mode != FileViewMode::Tree || is_clean)
                            .icon(icons::icon(semantic::CHEVRONS_UP_DOWN).size(px(14.0)).text_color(p.muted))
                            .tooltip("展开全部文件夹与分组")
                            .on_click(cx.listener(|this, _ev, _w, cx| this.expand_all(cx))),
                    )
                    // 全部折叠
                    .child(
                        Button::new("scm-collapse-all")
                            .ghost()
                            .xsmall()
                            .disabled(view_mode != FileViewMode::Tree || is_clean)
                            .icon(icons::icon(semantic::CHEVRONS_DOWN_UP).size(px(14.0)).text_color(p.muted))
                            .tooltip("折叠全部文件夹")
                            .on_click(cx.listener(|this, _ev, _w, cx| this.collapse_all(cx))),
                    )
                    // 刷新按钮
                    .child(
                        Button::new("scm-refresh-btn")
                            .ghost()
                            .xsmall()
                            .icon(if self.refreshing {
                                icons::icon(semantic::REFRESH).size(px(14.0)).text_color(p.accent)
                            } else {
                                icons::icon(semantic::REFRESH).size(px(14.0)).text_color(p.muted)
                            })
                            .tooltip("刷新工作区变动状态")
                            .on_click(cx.listener(|this, _ev, _w, cx| {
                                this.refreshing = true;
                                this.state.update(cx, |s, cx| s.refresh_status(false, cx));
                                cx.notify();
                            })),
                    ),
            )
            // 主体滚动画布
            .child(
                div()
                    .id("status-panel-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(if is_clean {
                        // 工作区干净空态
                        v_flex()
                            .w_full()
                            .min_h(px(220.0))
                            .px(px(24.0))
                            .py(px(32.0))
                            .items_center()
                            .justify_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .size(px(44.0))
                                    .rounded_full()
                                    .bg(p.added_bg)
                                    .border_1()
                                    .border_color(p.added.opacity(0.25))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icons::icon(semantic::CHECK_CIRCLE).size(px(20.0)).text_color(p.added)),
                            )
                            .child(
                                v_flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(FONT_SIZE_BASE))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.text)
                                            .child("工作区干净"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.faint)
                                            .child("当前分支没有未提交的文件更改。"),
                                    ),
                            )
                            .child(
                                Button::new("scm-goto-history-btn")
                                    .outline()
                                    .small()
                                    .icon(icons::icon(semantic::GIT_COMMIT).size(px(14.0)).text_color(p.accent))
                                    .label("查看提交图谱")
                                    .on_click(cx.listener(|this, _ev, _w, cx| {
                                        this.state.update(cx, |s, cx| {
                                            s.set_active_view(ActiveView::History, cx);
                                        });
                                    })),
                            )
                            .into_any_element()
                    } else if has_filter && total_filtered == 0 {
                        // 过滤无匹配空态
                        v_flex()
                            .w_full()
                            .px(px(20.0))
                            .py(px(40.0))
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .child(icons::icon(semantic::SEARCH).size(px(24.0)).text_color(p.faint.opacity(0.7)))
                            .child(
                                div()
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.muted)
                                    .child(format!("未找到匹配 “{trimmed_filter}” 的更改文件")),
                            )
                            .child(
                                Button::new("scm-clear-filter-btn")
                                    .ghost()
                                    .small()
                                    .label("清除筛选条件")
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.filter_input.update(cx, |input, cx| {
                                            input.set_value("", window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .py(px(4.0))
                            .gap(px(4.0))
                            // 1. 合并冲突（仅存在冲突时置顶显示）
                            .when(has_conflicts, |el| {
                                let paths_all = conflict_paths_all.clone();
                                let header_actions = vec![
                                    div()
                                        .id("scm-conflicts-stage-all")
                                        .p(px(2.0))
                                        .rounded(px(RADIUS_SM))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.conflict.opacity(0.2)))
                                        .tooltip(|w, cx| Tooltip::new("将全部冲突文件标记为已解决并暂存").build(w, cx))
                                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                                            cx.stop_propagation();
                                            let paths = paths_all.clone();
                                            this.state.update(cx, |s, cx| s.stage_files(paths, cx));
                                        }))
                                        .child(icons::icon(semantic::CHECK).size(px(13.0)).text_color(p.conflict))
                                        .into_any_element(),
                                ];
                                el.child(
                                    v_flex()
                                        .w_full()
                                        .child(self.render_section_header(
                                            "scm-header-conflicts",
                                            "合并冲突",
                                            grouped.conflicts.len(),
                                            filtered_conflicts,
                                            has_filter,
                                            self.conflicts_open,
                                            ScmSection::Conflicts,
                                            &p,
                                            header_actions,
                                            cx,
                                        ))
                                        .when(self.conflicts_open, |s| {
                                            s.child(self.render_section_body(
                                                ScmSection::Conflicts,
                                                &grouped.conflicts,
                                                view_mode,
                                                &trimmed_filter,
                                                selected_key.as_deref(),
                                                mode,
                                                &p,
                                                cx,
                                            ))
                                        }),
                                )
                            })
                            // 2. 暂存的更改
                            .child(
                                v_flex()
                                    .w_full()
                                    .child(self.render_section_header(
                                        "scm-header-staged",
                                        "暂存的更改",
                                        grouped.staged.len(),
                                        filtered_staged,
                                        has_filter,
                                        self.staged_open,
                                        ScmSection::Staged,
                                        &p,
                                        vec![
                                            div()
                                                .id("scm-unstage-all-btn")
                                                .p(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.active))
                                                .tooltip(|w, cx| Tooltip::new("取消暂存所有更改").build(w, cx))
                                                .on_click(cx.listener(|this, _ev, _w, cx| {
                                                    cx.stop_propagation();
                                                    this.state.update(cx, |s, cx| s.unstage_all(cx));
                                                }))
                                                .child(icons::icon(semantic::MINUS).size(px(13.0)).text_color(p.muted))
                                                .into_any_element(),
                                        ],
                                        cx,
                                    ))
                                    .when(self.staged_open && !grouped.staged.is_empty(), |s| {
                                        s.child(self.render_section_body(
                                            ScmSection::Staged,
                                            &grouped.staged,
                                            view_mode,
                                            &trimmed_filter,
                                            selected_key.as_deref(),
                                            mode,
                                            &p,
                                            cx,
                                        ))
                                    }),
                            )
                            // 3. 更改（未暂存 + 未跟踪去重）
                            .child(
                                v_flex()
                                    .w_full()
                                    .child(self.render_section_header(
                                        "scm-header-changes",
                                        "更改",
                                        grouped.changes.len(),
                                        filtered_changes,
                                        has_filter,
                                        self.changes_open,
                                        ScmSection::Changes,
                                        &p,
                                        vec![
                                            div()
                                                .id("scm-discard-all-btn")
                                                .p(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.deleted_bg))
                                                .tooltip(|w, cx| Tooltip::new("放弃全部更改（需二次确认）").build(w, cx))
                                                .on_click(cx.listener(move |this, _ev, window, cx| {
                                                    cx.stop_propagation();
                                                    this.prompt_discard_all_changes(&changes_for_discard, window, cx);
                                                }))
                                                .child(icons::icon(semantic::ROTATE_CCW).size(px(13.0)).text_color(p.muted))
                                                .into_any_element(),
                                            div()
                                                .id("scm-stage-all-btn")
                                                .p(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.active))
                                                .tooltip(|w, cx| Tooltip::new("暂存所有更改").build(w, cx))
                                                .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                    cx.stop_propagation();
                                                    this.stage_all_changes(&changes_for_stage, has_conflicts, cx);
                                                }))
                                                .child(icons::icon(semantic::PLUS).size(px(13.0)).text_color(p.muted))
                                                .into_any_element(),
                                        ],
                                        cx,
                                    ))
                                    .when(self.changes_open && !grouped.changes.is_empty(), |s| {
                                        s.child(self.render_section_body(
                                            ScmSection::Changes,
                                            &grouped.changes,
                                            view_mode,
                                            &trimmed_filter,
                                            selected_key.as_deref(),
                                            mode,
                                            &p,
                                            cx,
                                        ))
                                    }),
                            )
                            .when(self.refreshing, |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .gap(px(6.0))
                                        .text_size(px(FONT_SIZE_XS))
                                        .text_color(p.faint)
                                        .child(Spinner::new().with_size(Size::XSmall))
                                        .child("正在刷新状态…"),
                                )
                            })
                            .into_any_element()
                    }),
            )
    }
}
