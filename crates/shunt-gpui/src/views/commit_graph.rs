//! 提交历史拓扑图谱视图（1:1 复刻 `CommitGraph.tsx` 与迁移规格书 3.8）
//!
//! 架构要点：
//! - 顶部 40px 工具栏：分支筛选下拉（`Popover` + 预建检索框）、显示远端分支开关、
//!   定位 HEAD 按钮、刷新按钮、300ms 防抖关键词搜索框、提交计数/加载态、详情面板折叠开关。
//! - 表头 24px（图谱/提交说明/作者/时间/SHA）+ `uniform_list` 定高 30px 虚拟列表 +
//!   `graph_canvas::render_graph_cell` 矢量拓扑轨道 + 触底无限分页 + 底部 34px 状态条。
//! - 顶部可选「未提交的更改」虚拟行（点击跳转 `ActiveView::Changes`）。
//! - 完整提交行右键菜单（检出游离 HEAD、新建分支弹窗、创建标签弹窗、遴选、还原、
//!   重置 Soft/Mixed/Hard[高危 AlertDialog 二次确认]、复制完整/短 SHA/提交说明）。
//! - 所有弹窗内 `InputState` / `TextareaState` 均在调用 `open_dialog` 前预先 `cx.new` 创建。
//! - 垂直 `v_resizable` 组合图谱列表与 `CommitDetailPanelView`（支持折叠与尺寸持久化）。

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    Anchor, AnyElement, AnyView, App, AppContext, ClipboardItem, Context, Entity, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, ParentElement, Render, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::FluentBuilder, px, uniform_list,
};
use gpui_component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::{AlertDialog, Dialog, DialogButtonProps};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::popover::Popover;
use gpui_component::scroll::ScrollableElement;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, ResizableState, WindowExt, h_flex, resizable_panel, v_resizable};
use shunt_core::{
    BranchItem, CommitNode, FileDeltaStatus, RepositoryInfo, ResetMode, TagItem,
};

use crate::icons::{icon, semantic};
use crate::persistence::{MAX_SPLIT_GRAPH_DETAIL, MIN_SPLIT_GRAPH_DETAIL};
use crate::state::{
    ActiveView, DEFAULT_COMMITS_PAGE_SIZE, GitAppState, LoadCommitsOptions, NoticeKind,
};
use crate::theme::{
    self, FONT_SIZE_BADGE, FONT_SIZE_GRAPH, FONT_SIZE_MICRO, FONT_SIZE_SM, FONT_SIZE_XS,
    GRAPH_FOOTER_HEIGHT, GRAPH_HEADER_HEIGHT, GRAPH_TOOLBAR_HEIGHT, GitPalette, RADIUS_SM,
};
use crate::views::commit_detail_panel::{
    CommitDetailPanelView, format_absolute_time, format_relative_time,
};
use crate::views::graph_canvas::{
    GraphLayout, ROW_HEIGHT, lane_color, render_graph_cell, render_uncommitted_graph_cell,
};

/// 关键词搜索防抖时长（ms）
const SEARCH_DEBOUNCE_MS: u64 = 300;
/// 滚动触底预加载阈值（距列表尾部剩余行数）
const LOAD_MORE_THRESHOLD_ROWS: usize = 15;
/// 每次分页加载条数
const COMMITS_BATCH_SIZE: usize = 100;
/// 未展开/无持久化时的默认下栏高度（px）
const DEFAULT_DETAIL_PANEL_HEIGHT: f32 = 300.0;

// ============================================================================
// Ref 药丸归一化
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefBadgeKind {
    HeadBranch,
    DetachedHead,
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone)]
struct NormalizedRefBadge {
    kind: RefBadgeKind,
    label: String,
    ahead: usize,
    behind: usize,
    title: String,
}

/// 归一化提交节点的 Ref 徽章（对齐规格书 3.8.3：HEAD+当前分支合并药丸，其次本地/远端/标签）
fn normalize_commit_refs(
    commit: &CommitNode,
    current_branch: Option<&str>,
    repo_info: Option<&RepositoryInfo>,
    local_branch_meta: &HashMap<String, &BranchItem>,
    tag_meta: &HashMap<String, &TagItem>,
) -> Vec<NormalizedRefBadge> {
    let mut badges = Vec::new();
    let has_explicit_head = commit.refs.iter().any(|r| r.is_head);
    let is_head_commit = has_explicit_head
        || repo_info
            .and_then(|info| info.head_commit_sha.as_deref())
            .is_some_and(|sha| sha == commit.sha);
    let is_detached = repo_info.is_some_and(|info| info.is_detached) || current_branch.is_none();

    let mut consumed_current_branch = false;
    if is_head_commit {
        if !is_detached && let Some(branch) = current_branch {
            let meta = local_branch_meta.get(branch).copied();
            let title = match meta.and_then(|m| m.upstream.as_deref()) {
                Some(up) => format!("当前检出分支 {branch}（上游：{up}）"),
                None => format!("当前检出分支 {branch}"),
            };
            badges.push(NormalizedRefBadge {
                kind: RefBadgeKind::HeadBranch,
                label: branch.to_string(),
                ahead: meta.map(|m| m.ahead).unwrap_or(0),
                behind: meta.map(|m| m.behind).unwrap_or(0),
                title,
            });
            consumed_current_branch = true;
        } else {
            badges.push(NormalizedRefBadge {
                kind: RefBadgeKind::DetachedHead,
                label: "HEAD".to_string(),
                ahead: 0,
                behind: 0,
                title: format!("游离 HEAD ({})", commit.short_sha),
            });
        }
    }

    let mut locals = Vec::new();
    let mut remotes = Vec::new();
    let mut tags = Vec::new();
    let mut seen = HashSet::new();

    for r in &commit.refs {
        if r.is_head && r.name == "HEAD" {
            continue;
        }
        if consumed_current_branch && !r.is_remote && !r.is_tag && Some(r.name.as_str()) == current_branch {
            continue;
        }
        let prefix = if r.is_tag {
            't'
        } else if r.is_remote {
            'r'
        } else {
            'l'
        };
        if !seen.insert((prefix, r.name.clone())) {
            continue;
        }

        if r.is_tag {
            let title = match tag_meta.get(&r.name).copied() {
                Some(meta) if meta.is_annotated => match meta.message.as_deref() {
                    Some(msg) if !msg.is_empty() => format!("附注标签 {}：{msg}", r.name),
                    _ => format!("标签 {}", r.name),
                },
                _ => format!("标签 {}", r.name),
            };
            tags.push(NormalizedRefBadge {
                kind: RefBadgeKind::Tag,
                label: r.name.clone(),
                ahead: 0,
                behind: 0,
                title,
            });
        } else if r.is_remote {
            remotes.push(NormalizedRefBadge {
                kind: RefBadgeKind::Remote,
                label: r.name.clone(),
                ahead: 0,
                behind: 0,
                title: format!("远端分支 {}", r.name),
            });
        } else {
            let meta = local_branch_meta.get(&r.name).copied();
            let title = match meta.and_then(|m| m.upstream.as_deref()) {
                Some(up) => format!("本地分支 {}（上游：{up}）", r.name),
                None => format!("本地分支 {}", r.name),
            };
            locals.push(NormalizedRefBadge {
                kind: RefBadgeKind::Local,
                label: r.name.clone(),
                ahead: meta.map(|m| m.ahead).unwrap_or(0),
                behind: meta.map(|m| m.behind).unwrap_or(0),
                title,
            });
        }
    }

    badges.extend(locals);
    badges.extend(remotes);
    badges.extend(tags);
    badges
}

fn text_tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let msg: SharedString = text.into();
    move |_window, cx| cx.new(|_| Tooltip::new(msg.clone())).into()
}

/// 辅助计算颜色透明度副本
#[inline]
fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: (color.a * alpha).clamp(0.0, 1.0),
        ..color
    }
}

// ============================================================================
// 弹窗内部独立状态视图（在 open_dialog 之前预先 cx.new 创建）
// ============================================================================

struct CreateBranchDialogView {
    state: Entity<GitAppState>,
    commit: CommitNode,
    name_input: Entity<InputState>,
    checkout_after: bool,
    error_msg: Option<String>,
    focused_once: Cell<bool>,
}

impl CreateBranchDialogView {
    fn new(
        state: Entity<GitAppState>,
        commit: CommitNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如：feature/my-change")
                .clean_on_escape()
        });
        Self {
            state,
            commit,
            name_input,
            checkout_after: true,
            error_msg: None,
            focused_once: Cell::new(false),
        }
    }

    /// 校验输入并触发创建分支，返回 `true` 允许关闭弹窗，`false` 保持弹窗显示错误
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let trimmed = self.name_input.read(cx).value().trim().to_string();
        if trimmed.is_empty() {
            self.error_msg = Some("请输入分支名称".to_string());
            cx.notify();
            return false;
        }
        if trimmed.chars().any(char::is_whitespace) {
            self.error_msg = Some("分支名称不能包含空格".to_string());
            cx.notify();
            return false;
        }
        self.error_msg = None;
        let sha = self.commit.sha.clone();
        let checkout = self.checkout_after;
        self.state.update(cx, |s, cx| {
            s.create_branch_at(trimmed, sha, checkout, cx);
        });
        true
    }
}

impl Render for CreateBranchDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused_once.replace(true) {
            let input = self.name_input.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |s, cx| s.focus(window, cx));
            });
        }
        let p = theme::palette(self.state.read(cx).theme);
        let mono_font = cx.theme().mono_font_family.clone();
        let view = cx.entity().clone();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .text_size(px(FONT_SIZE_SM))
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.border_muted)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(mono_font)
                            .text_color(p.accent)
                            .flex_shrink_0()
                            .child(self.commit.short_sha.clone()),
                    )
                    .child(
                        div()
                            .text_color(p.muted)
                            .truncate()
                            .child(self.commit.summary.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.muted)
                            .child("新分支名称"),
                    )
                    .child(Input::new(&self.name_input)),
            )
            .child(
                Checkbox::new("dialog-branch-checkout")
                    .label("创建后立即检出切换到该分支")
                    .checked(self.checkout_after)
                    .on_click(move |checked, _window, cx| {
                        let next = *checked;
                        view.update(cx, |this, cx| {
                            this.checkout_after = next;
                            cx.notify();
                        });
                    }),
            )
            .when_some(self.error_msg.clone(), |d, err| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(FONT_SIZE_XS))
                        .text_color(p.deleted)
                        .child(icon(semantic::ALERT_TRIANGLE).size(px(13.0)))
                        .child(err),
                )
            })
    }
}

struct CreateTagDialogView {
    state: Entity<GitAppState>,
    commit: CommitNode,
    name_input: Entity<InputState>,
    message_input: Entity<TextareaState>,
    error_msg: Option<String>,
    focused_once: Cell<bool>,
}

impl CreateTagDialogView {
    fn new(
        state: Entity<GitAppState>,
        commit: CommitNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如：v1.0.0")
                .clean_on_escape()
        });
        let message_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("输入版本发布说明或备注…")
        });
        Self {
            state,
            commit,
            name_input,
            message_input,
            error_msg: None,
            focused_once: Cell::new(false),
        }
    }

    /// 校验输入并触发创建标签，返回 `true` 允许关闭弹窗，`false` 保持弹窗显示错误
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let trimmed = self.name_input.read(cx).value().trim().to_string();
        if trimmed.is_empty() {
            self.error_msg = Some("请输入标签名称".to_string());
            cx.notify();
            return false;
        }
        if trimmed.chars().any(char::is_whitespace) {
            self.error_msg = Some("标签名称不能包含空格".to_string());
            cx.notify();
            return false;
        }
        self.error_msg = None;
        let msg = self.message_input.read(cx).value().trim().to_string();
        let opt_msg = (!msg.is_empty()).then_some(msg);
        let sha = self.commit.sha.clone();
        self.state.update(cx, |s, cx| {
            s.create_tag(trimmed, Some(sha), opt_msg, cx);
        });
        true
    }
}

impl Render for CreateTagDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused_once.replace(true) {
            let input = self.name_input.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |s, cx| s.focus(window, cx));
            });
        }
        let p = theme::palette(self.state.read(cx).theme);
        let mono_font = cx.theme().mono_font_family.clone();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .text_size(px(FONT_SIZE_SM))
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.border_muted)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(mono_font)
                            .text_color(p.accent)
                            .flex_shrink_0()
                            .child(self.commit.short_sha.clone()),
                    )
                    .child(
                        div()
                            .text_color(p.muted)
                            .truncate()
                            .child(self.commit.summary.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.muted)
                            .child("标签名称"),
                    )
                    .child(Input::new(&self.name_input)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.muted)
                            .child("附注说明（可选，留空将创建轻量标签）"),
                    )
                    .child(Textarea::new(&self.message_input).h(px(76.0))),
            )
            .when_some(self.error_msg.clone(), |d, err| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(FONT_SIZE_XS))
                        .text_color(p.deleted)
                        .child(icon(semantic::ALERT_TRIANGLE).size(px(13.0)))
                        .child(err),
                )
            })
    }
}

/// 打开「从此提交创建分支」弹窗（先创建独立视图实体，避免重入丢失输入状态）
fn open_create_branch_dialog(
    state: Entity<GitAppState>,
    commit: CommitNode,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog_view = cx.new(|cx| CreateBranchDialogView::new(state, commit, window, cx));
    window.open_dialog(cx, move |dialog: Dialog, _window, _cx| {
        let view_render = dialog_view.clone();
        let view_submit = dialog_view.clone();
        dialog
            .title("从此提交创建分支")
            .width(px(440.0))
            .overlay_closable(true)
            .child(view_render)
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("dialog-branch-cancel")
                            .label("取消")
                            .outline()
                            .on_click(|_ev, window, cx| {
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("dialog-branch-submit")
                            .label("创建分支")
                            .primary()
                            .on_click(move |_ev, window, cx| {
                                let ok = view_submit.update(cx, |v, cx| v.submit(cx));
                                if ok {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}

/// 打开「在此提交创建标签」弹窗
fn open_create_tag_dialog(
    state: Entity<GitAppState>,
    commit: CommitNode,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog_view = cx.new(|cx| CreateTagDialogView::new(state, commit, window, cx));
    window.open_dialog(cx, move |dialog: Dialog, _window, _cx| {
        let view_render = dialog_view.clone();
        let view_submit = dialog_view.clone();
        dialog
            .title("在此提交创建标签 (Tag)")
            .width(px(440.0))
            .overlay_closable(true)
            .child(view_render)
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("dialog-tag-cancel")
                            .label("取消")
                            .outline()
                            .on_click(|_ev, window, cx| {
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("dialog-tag-submit")
                            .label("创建标签")
                            .primary()
                            .on_click(move |_ev, window, cx| {
                                let ok = view_submit.update(cx, |v, cx| v.submit(cx));
                                if ok {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}

/// 打开 Hard Reset 高危二次确认 `AlertDialog`
fn open_hard_reset_alert(
    state: Entity<GitAppState>,
    commit: CommitNode,
    current_branch: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let branch_text = current_branch
        .map(|b| format!("（{b}）"))
        .unwrap_or_default();
    let desc = format!(
        "确定将当前分支{branch_text}强制硬重置至提交 {}（{}）吗？\n\n高危警告：Hard 重置会直接覆盖暂存区与工作区，所有尚未提交的本地修改和后续孤立提交都可能永久丢失且无法找回！",
        commit.short_sha, commit.summary
    );
    let target_sha = commit.sha;
    window.open_alert_dialog(cx, move |alert: AlertDialog, _window, _cx| {
        let st = state.clone();
        let sha = target_sha.clone();
        alert
            .title("确认硬重置 (git reset --hard)")
            .description(desc.clone())
            .width(px(448.0))
            .show_cancel(true)
            .button_props(
                DialogButtonProps::default()
                    .ok_text("确认执行 Hard 重置")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("取消")
                    .show_cancel(true)
                    .on_ok(move |_ev, _window, cx| {
                        let target = sha.clone();
                        st.update(cx, |s, cx| {
                            s.reset_to_commit(target, ResetMode::Hard, cx);
                        });
                        true
                    }),
            )
    });
}

// ============================================================================
// 主视图：CommitGraphView
// ============================================================================

/// 提交图谱主视图（含工具栏、拓扑画布虚拟列表与可折叠详情面板）
pub struct CommitGraphView {
    state: Entity<GitAppState>,
    detail_panel: Entity<CommitDetailPanelView>,
    graph_layout: GraphLayout,
    layout_fingerprint: (usize, Option<String>, Option<String>, Option<String>),
    list_scroll_handle: UniformListScrollHandle,
    list_focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    branch_filter_input: Entity<InputState>,
    branch_menu_open: bool,
    show_detail_panel: bool,
    split_resizable_state: Entity<ResizableState>,
    last_persisted_detail_height: Option<f32>,
    last_search_query_synced: String,
    search_debounce_task: Option<Task<()>>,
    last_load_more_len: usize,
    copied_sha: Option<String>,
    copied_reset_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for CommitGraphView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.list_focus_handle.clone()
    }
}

impl CommitGraphView {
    /// 创建提交图谱主视图（`detail_diff_view` 为外部注入的 History 模式 Diff 视图）
    pub fn new(
        state: Entity<GitAppState>,
        detail_diff_view: AnyView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_commits_len;
        let initial_first_sha;
        let initial_last_sha;
        let initial_head_sha;
        let initial_search;
        let initial_detail_height;
        let initial_layout;
        {
            let s = state.read(cx);
            initial_commits_len = s.commits.len();
            initial_first_sha = s.commits.first().map(|c| c.sha.clone());
            initial_last_sha = s.commits.last().map(|c| c.sha.clone());
            initial_head_sha = s
                .repo_info
                .as_ref()
                .and_then(|info| info.head_commit_sha.clone());
            initial_search = s.graph_search_query.clone();
            initial_detail_height = s.split_graph_detail;
            initial_layout = GraphLayout::build(&s.commits, initial_head_sha.as_deref());
        }

        let detail_panel = cx.new(|cx| {
            CommitDetailPanelView::new(state.clone(), detail_diff_view, window, cx)
        });
        let split_resizable_state = cx.new(|_| ResizableState::default());
        let list_scroll_handle = UniformListScrollHandle::new();
        let list_focus_handle = cx.focus_handle();

        let search_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder("搜索 SHA、提交说明、作者…")
                .clean_on_escape();
            if !initial_search.is_empty() {
                input = input.default_value(initial_search.clone());
            }
            input
        });
        let branch_filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("过滤分支名…")
                .clean_on_escape()
        });

        let weak_self = cx.entity().downgrade();
        let weak_self_close = cx.entity().downgrade();
        detail_panel.update(cx, |panel, _| {
            panel.set_on_jump_to_commit(move |sha, _window, cx| {
                let _ = weak_self.update(cx, |this, cx| {
                    this.jump_to_commit_sha(&sha, cx);
                });
            });
            panel.set_on_close(move |_window, cx| {
                let _ = weak_self_close.update(cx, |this, cx| {
                    this.show_detail_panel = false;
                    cx.notify();
                });
            });
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&state, |this, state, cx| {
            this.sync_from_state(&state, cx);
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(&search_input, |this, input, event, cx| {
            match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    this.schedule_search(query, cx);
                }
                InputEvent::PressEnter { .. } => {
                    let query = input.read(cx).value().to_string();
                    this.dispatch_search_now(query, cx);
                }
                _ => {}
            }
        }));
        subscriptions.push(cx.subscribe(&branch_filter_input, |_this, _input, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));

        Self {
            state,
            detail_panel,
            graph_layout: initial_layout,
            layout_fingerprint: (
                initial_commits_len,
                initial_first_sha,
                initial_last_sha,
                initial_head_sha,
            ),
            list_scroll_handle,
            list_focus_handle,
            search_input,
            branch_filter_input,
            branch_menu_open: false,
            show_detail_panel: true,
            split_resizable_state,
            last_persisted_detail_height: initial_detail_height,
            last_search_query_synced: initial_search,
            search_debounce_task: None,
            last_load_more_len: usize::MAX,
            copied_sha: None,
            copied_reset_task: None,
            _subscriptions: subscriptions,
        }
    }

    /// 同步 `GitAppState` 变化并按指纹缓存重建拓扑布局
    fn sync_from_state(&mut self, state: &Entity<GitAppState>, cx: &mut Context<Self>) {
        let (fp, head_sha_opt, commits_len, has_more) = {
            let s = state.read(cx);
            let head_sha = s
                .repo_info
                .as_ref()
                .and_then(|info| info.head_commit_sha.clone());
            let fp = (
                s.commits.len(),
                s.commits.first().map(|c| c.sha.clone()),
                s.commits.last().map(|c| c.sha.clone()),
                head_sha.clone(),
            );
            (fp, head_sha, s.commits.len(), s.commits_has_more)
        };

        if fp != self.layout_fingerprint {
            let commits_snapshot = state.read(cx).commits.clone();
            self.graph_layout = GraphLayout::build(&commits_snapshot, head_sha_opt.as_deref());
            self.layout_fingerprint = fp;
            if commits_len < self.last_load_more_len || has_more {
                self.last_load_more_len = usize::MAX;
            }
        }
    }

    /// 300ms 防抖触发后端关键词搜索
    fn schedule_search(&mut self, query: String, cx: &mut Context<Self>) {
        // 避免外部同步 set_value 回写相同关键词时触发重复后端查询
        if query == self.last_search_query_synced {
            self.search_debounce_task = None;
            return;
        }
        self.search_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SEARCH_DEBOUNCE_MS))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.search_debounce_task = None;
                v.last_search_query_synced = query.clone();
                v.state.update(cx, |s, cx| {
                    s.set_graph_search_query(query, cx);
                });
            });
        }));
    }

    /// 立即派发搜索请求（Enter 或重置筛选时调用）
    fn dispatch_search_now(&mut self, query: String, cx: &mut Context<Self>) {
        self.search_debounce_task = None;
        self.last_search_query_synced = query.clone();
        self.state.update(cx, |s, cx| {
            s.set_graph_search_query(query, cx);
        });
    }

    /// 计算是否有顶部「未提交变更」虚拟行
    fn has_uncommitted_row(&self, cx: &App) -> bool {
        let s = self.state.read(cx);
        s.status.as_ref().is_some_and(|st| !st.is_clean) && s.graph_search_query.trim().is_empty()
    }

    /// 在图谱列表中滚动定位并选中指定提交 SHA
    fn jump_to_commit_sha(&mut self, sha: &str, cx: &mut Context<Self>) {
        let row_offset = usize::from(self.has_uncommitted_row(cx));
        let Some(&idx) = self.graph_layout.sha_to_index.get(sha) else {
            let short: String = sha.chars().take(7).collect();
            self.state.update(cx, |s, cx| {
                s.show_notice(
                    NoticeKind::Info,
                    format!("提交 {short} 不在当前已加载视图中（可能尚未加载或已被当前筛选过滤）"),
                    cx,
                );
            });
            return;
        };
        let target = self.state.read(cx).commits.get(idx).cloned();
        if let Some(commit) = target {
            self.list_scroll_handle
                .scroll_to_item(idx + row_offset, ScrollStrategy::Center);
            self.show_detail_panel = true;
            self.state.update(cx, |s, cx| {
                s.select_commit(Some(commit), None, cx);
            });
            cx.notify();
        }
    }

    /// 定位到当前 HEAD 提交
    fn locate_head(&mut self, cx: &mut Context<Self>) {
        let target_idx = self.graph_layout.head_index;
        let row_offset = usize::from(self.has_uncommitted_row(cx));
        let Some(idx) = target_idx else {
            self.state.update(cx, |s, cx| {
                s.show_notice(
                    NoticeKind::Info,
                    "当前筛选视图中未找到 HEAD 提交，可尝试切换为「全部分支」或清空搜索",
                    cx,
                );
            });
            return;
        };
        let target = self.state.read(cx).commits.get(idx).cloned();
        if let Some(commit) = target {
            self.list_scroll_handle
                .scroll_to_item(idx + row_offset, ScrollStrategy::Center);
            self.state.update(cx, |s, cx| {
                s.select_commit(Some(commit), None, cx);
            });
            cx.notify();
        }
    }

    /// 复制短/完整 SHA 并提供 1500ms Check 反馈
    fn copy_commit_sha_inline(&mut self, commit: &CommitNode, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(commit.sha.clone()));
        let msg = format!("已复制完整 SHA：{}", commit.short_sha);
        self.state.update(cx, |s, cx| {
            s.show_notice(NoticeKind::Info, msg, cx);
        });
        self.copied_sha = Some(commit.sha.clone());
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.copied_sha = None;
                v.copied_reset_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 处理虚拟列表键盘上下 / Home / End 导航
    fn handle_list_key_down(&mut self, key: &str, cx: &mut Context<Self>) {
        let (commits_len, selected_sha) = {
            let s = self.state.read(cx);
            (
                s.commits.len(),
                s.selected_commit.as_ref().map(|c| c.sha.clone()),
            )
        };
        if commits_len == 0 {
            return;
        }
        let cur_idx = selected_sha
            .as_deref()
            .and_then(|sha| self.graph_layout.sha_to_index.get(sha).copied());

        let next_idx = match key {
            "down" => Some(cur_idx.map(|i| (i + 1).min(commits_len - 1)).unwrap_or(0)),
            "up" => Some(cur_idx.map(|i| i.saturating_sub(1)).unwrap_or(0)),
            "home" => Some(0),
            "end" => Some(commits_len - 1),
            _ => None,
        };

        if let Some(target_idx) = next_idx && Some(target_idx) != cur_idx {
            let row_offset = usize::from(self.has_uncommitted_row(cx));
            let commit = self.state.read(cx).commits.get(target_idx).cloned();
            if let Some(c) = commit {
                self.list_scroll_handle
                    .scroll_to_item(target_idx + row_offset, ScrollStrategy::Top);
                self.state.update(cx, |s, cx| {
                    s.select_commit(Some(c), None, cx);
                });
                cx.notify();
            }
        }
    }

    /// 渲染单个 Ref 药丸徽章（挂载稳定 ID 与悬停详情 tooltip）
    fn render_ref_badge(
        badge_id: SharedString,
        badge: &NormalizedRefBadge,
        node_lane_color: Hsla,
        p: &GitPalette,
        mono_font: SharedString,
    ) -> AnyElement {
        let tip = badge.title.clone();
        match badge.kind {
            RefBadgeKind::HeadBranch => div()
                .id(badge_id)
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_SM))
                .bg(node_lane_color)
                .text_color(gpui::rgb(0xFFFFFF))
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .max_w(px(200.0))
                .flex_shrink_0()
                .tooltip(text_tooltip(tip))
                .child(icon(semantic::CIRCLE_DOT).size(px(10.0)).flex_shrink_0())
                .child(div().truncate().child(badge.label.clone()))
                .when(badge.ahead > 0 || badge.behind > 0, |d| {
                    let mut ab = String::new();
                    if badge.ahead > 0 {
                        ab.push_str(&format!("↑{}", badge.ahead));
                    }
                    if badge.ahead > 0 && badge.behind > 0 {
                        ab.push(' ');
                    }
                    if badge.behind > 0 {
                        ab.push_str(&format!("↓{}", badge.behind));
                    }
                    d.child(
                        div()
                            .ml(px(2.0))
                            .px(px(4.0))
                            .rounded(px(3.0))
                            .bg(gpui::rgba(0x00000033))
                            .text_size(px(FONT_SIZE_MICRO))
                            .flex_shrink_0()
                            .child(ab),
                    )
                })
                .into_any_element(),
            RefBadgeKind::DetachedHead => div()
                .id(badge_id)
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_SM))
                .bg(p.modified_bg)
                .border_1()
                .border_color(with_alpha(p.modified, 0.55))
                .text_color(p.modified)
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .flex_shrink_0()
                .tooltip(text_tooltip(tip))
                .child(icon(semantic::CIRCLE_DOT).size(px(10.0)).flex_shrink_0())
                .child("HEAD")
                .into_any_element(),
            RefBadgeKind::Remote => div()
                .id(badge_id)
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_SM))
                .bg(p.renamed_bg)
                .border_1()
                .border_color(with_alpha(p.renamed, 0.40))
                .text_color(p.renamed)
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .max_w(px(170.0))
                .flex_shrink_0()
                .tooltip(text_tooltip(tip))
                .child(icon(semantic::GLOBE).size(px(10.0)).flex_shrink_0())
                .child(div().truncate().child(badge.label.clone()))
                .into_any_element(),
            RefBadgeKind::Tag => div()
                .id(badge_id)
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_SM))
                .bg(p.modified_bg)
                .border_1()
                .border_color(with_alpha(p.modified, 0.40))
                .text_color(p.modified)
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .max_w(px(150.0))
                .flex_shrink_0()
                .tooltip(text_tooltip(tip))
                .child(icon(semantic::TAG).size(px(10.0)).flex_shrink_0())
                .child(div().truncate().child(badge.label.clone()))
                .into_any_element(),
            RefBadgeKind::Local => div()
                .id(badge_id)
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_SM))
                .bg(p.panel)
                .border_1()
                .border_color(with_alpha(node_lane_color, 0.44))
                .text_color(p.text)
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .max_w(px(170.0))
                .flex_shrink_0()
                .tooltip(text_tooltip(tip))
                .child(
                    icon(semantic::GIT_BRANCH)
                        .size(px(10.0))
                        .text_color(node_lane_color)
                        .flex_shrink_0(),
                )
                .child(div().truncate().child(badge.label.clone()))
                .into_any_element(),
        }
    }

    /// 渲染分支筛选下拉浮层内容
    fn render_branch_dropdown_content(&self, view: Entity<Self>, cx: &App) -> AnyElement {
        let s = self.state.read(cx);
        let p = theme::palette(s.theme);
        let mono_font = cx.theme().mono_font_family.clone();
        let active_filter = s.graph_branch_filter.clone();
        let current_branch = s.current_branch.clone();
        let include_remotes = s.graph_include_remotes;
        let kw = self
            .branch_filter_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();

        let local_branches: Vec<String> = s
            .branches
            .as_ref()
            .map(|b| {
                b.local_branches
                    .iter()
                    .filter(|name| kw.is_empty() || name.to_lowercase().contains(&kw))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let remote_branches: Vec<String> = if include_remotes {
            s.branches
                .as_ref()
                .map(|b| {
                    b.remote_branches
                        .iter()
                        .filter(|name| kw.is_empty() || name.to_lowercase().contains(&kw))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let view_all = view.clone();
        let state_all = self.state.clone();
        let is_all = active_filter.is_none();

        let mut list_box = div()
            .id("graph-branch-menu-scroll")
            .w_full()
            .max_h(px(288.0))
            .overflow_y_scrollbar()
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .text_size(px(FONT_SIZE_SM))
            .child(
                div()
                    .id("graph-filter-all-branches")
                    .w_full()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(is_all, |d| {
                        d.bg(p.accent_em)
                            .text_color(gpui::rgb(0xFFFFFF))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!is_all, |d| d.text_color(p.text).hover(move |s| s.bg(p.hover)))
                    .on_click(move |_ev, _window, cx| {
                        state_all.update(cx, |st, cx| {
                            st.set_graph_branch_filter(None, cx);
                        });
                        view_all.update(cx, |v, cx| {
                            v.branch_menu_open = false;
                            cx.notify();
                        });
                    })
                    .child("全部分支")
                    .when(is_all, |d| d.child(icon(semantic::CHECK).size(px(14.0)))),
            );

        if let Some(ref cur_b) = current_branch {
            let is_cur_active = active_filter.as_deref() == Some(cur_b.as_str());
            let cur_clone = cur_b.clone();
            let view_cur = view.clone();
            let state_cur = self.state.clone();
            list_box = list_box.child(
                div()
                    .id("graph-filter-current-branch")
                    .w_full()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .when(is_cur_active, |d| {
                        d.bg(p.accent_em)
                            .text_color(gpui::rgb(0xFFFFFF))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!is_cur_active, |d| {
                        d.text_color(p.text).hover(move |s| s.bg(p.hover))
                    })
                    .on_click(move |_ev, _window, cx| {
                        let b = cur_clone.clone();
                        state_cur.update(cx, |st, cx| {
                            st.set_graph_branch_filter(Some(b), cx);
                        });
                        view_cur.update(cx, |v, cx| {
                            v.branch_menu_open = false;
                            cx.notify();
                        });
                    })
                    .child(div().truncate().child(format!("仅当前分支 ({cur_b})")))
                    .when(is_cur_active, |d| {
                        d.child(icon(semantic::CHECK).size(px(14.0)).flex_shrink_0())
                    }),
            );
        }

        if !local_branches.is_empty() {
            list_box = list_box.child(
                div()
                    .px(px(8.0))
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .text_size(px(FONT_SIZE_BADGE))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.faint)
                    .child(format!("本地分支 ({})", local_branches.len())),
            );
            for (ix, name) in local_branches.into_iter().enumerate() {
                let is_active = active_filter.as_deref() == Some(name.as_str());
                let is_curr = current_branch.as_deref() == Some(name.as_str());
                let name_click = name.clone();
                let view_item = view.clone();
                let state_item = self.state.clone();
                list_box = list_box.child(
                    div()
                        .id(SharedString::from(format!("graph-filter-local-{ix}-{name}")))
                        .w_full()
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .when(is_active, |d| {
                            d.bg(p.accent_em)
                                .text_color(gpui::rgb(0xFFFFFF))
                                .font_weight(gpui::FontWeight::MEDIUM)
                        })
                        .when(!is_active, |d| {
                            d.text_color(p.text).hover(move |s| s.bg(p.hover))
                        })
                        .on_click(move |_ev, _window, cx| {
                            let b = name_click.clone();
                            state_item.update(cx, |st, cx| {
                                st.set_graph_branch_filter(Some(b), cx);
                            });
                            view_item.update(cx, |v, cx| {
                                v.branch_menu_open = false;
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .min_w_0()
                                .child(icon(semantic::GIT_BRANCH).size(px(12.0)).flex_shrink_0())
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .truncate()
                                        .child(name),
                                )
                                .when(is_curr, |d| {
                                    d.child(
                                        div()
                                            .px(px(4.0))
                                            .rounded(px(3.0))
                                            .text_size(px(FONT_SIZE_MICRO))
                                            .flex_shrink_0()
                                            .when(is_active, |b| {
                                                b.bg(gpui::rgba(0xFFFFFF33))
                                                    .text_color(gpui::rgb(0xFFFFFF))
                                            })
                                            .when(!is_active, |b| {
                                                b.bg(p.select).text_color(p.accent)
                                            })
                                            .child("当前"),
                                    )
                                }),
                        )
                        .when(is_active, |d| {
                            d.child(icon(semantic::CHECK).size(px(12.0)).flex_shrink_0())
                        }),
                );
            }
        }

        if !remote_branches.is_empty() {
            list_box = list_box.child(
                div()
                    .px(px(8.0))
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .text_size(px(FONT_SIZE_BADGE))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.faint)
                    .child(format!("远端分支 ({})", remote_branches.len())),
            );
            for (ix, name) in remote_branches.into_iter().enumerate() {
                let is_active = active_filter.as_deref() == Some(name.as_str());
                let name_click = name.clone();
                let view_item = view.clone();
                let state_item = self.state.clone();
                list_box = list_box.child(
                    div()
                        .id(SharedString::from(format!("graph-filter-remote-{ix}-{name}")))
                        .w_full()
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .when(is_active, |d| {
                            d.bg(p.accent_em)
                                .text_color(gpui::rgb(0xFFFFFF))
                                .font_weight(gpui::FontWeight::MEDIUM)
                        })
                        .when(!is_active, |d| {
                            d.text_color(p.muted)
                                .hover(move |s| s.bg(p.hover).text_color(p.text))
                        })
                        .on_click(move |_ev, _window, cx| {
                            let b = name_click.clone();
                            state_item.update(cx, |st, cx| {
                                st.set_graph_branch_filter(Some(b), cx);
                            });
                            view_item.update(cx, |v, cx| {
                                v.branch_menu_open = false;
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .min_w_0()
                                .child(
                                    icon(semantic::GLOBE)
                                        .size(px(12.0))
                                        .text_color(if is_active {
                                            gpui::rgb(0xFFFFFF).into()
                                        } else {
                                            p.renamed
                                        })
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .truncate()
                                        .child(name),
                                ),
                        )
                        .when(is_active, |d| {
                            d.child(icon(semantic::CHECK).size(px(12.0)).flex_shrink_0())
                        }),
                );
            }
        }

        div()
            .w(px(256.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(p.border_muted)
                    .child(
                        Input::new(&self.branch_filter_input)
                            .cleanable(true)
                            .prefix(icon(semantic::SEARCH).size(px(12.0)).text_color(p.faint)),
                    ),
            )
            .child(list_box)
            .into_any_element()
    }
}

impl Render for CommitGraphView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 若外部（如切换仓库）变更了 graph_search_query，同步回搜索框（避免覆盖用户在途防抖输入）
        let state_search_query = self.state.read(cx).graph_search_query.clone();
        if self.search_debounce_task.is_none() && state_search_query != self.last_search_query_synced
        {
            self.last_search_query_synced = state_search_query.clone();
            let input = self.search_input.clone();
            let query_for_sync = state_search_query.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |s, cx| {
                    if s.value().as_ref() != query_for_sync.as_str() {
                        s.set_value(query_for_sync, window, cx);
                    }
                });
            });
        }

        // 确保渲染期拓扑布局与最新提交列表保持一致
        let state_entity = self.state.clone();
        self.sync_from_state(&state_entity, cx);

        let (
            mode,
            branch_filter,
            include_remotes,
            current_branch,
            commits_len,
            commits_total,
            commits_has_more,
            commits_loading,
            commits_loading_more,
            has_uncommitted_row,
            staged_cnt,
            unstaged_cnt,
            untracked_cnt,
            conflicted_cnt,
            persisted_detail_height,
            loading_busy,
        ) = {
            let s = self.state.read(cx);
            let staged = s.status.as_ref().map(|st| st.staged.len()).unwrap_or(0);
            let untracked = s.status.as_ref().map(|st| st.untracked.len()).unwrap_or(0);
            let mut conflict_paths = HashSet::new();
            let mut unstaged_non_conflict = 0usize;
            if let Some(st) = s.status.as_ref() {
                for item in &st.conflicted {
                    conflict_paths.insert(item.path.as_str());
                }
                for item in &st.unstaged {
                    if item.status == FileDeltaStatus::Conflicted {
                        conflict_paths.insert(item.path.as_str());
                    } else {
                        unstaged_non_conflict += 1;
                    }
                }
            }
            let has_uncommitted = s.status.as_ref().is_some_and(|st| !st.is_clean)
                && s.graph_search_query.trim().is_empty();
            (
                s.theme,
                s.graph_branch_filter.clone(),
                s.graph_include_remotes,
                s.current_branch.clone(),
                s.commits.len(),
                s.commits_total,
                s.commits_has_more,
                s.commits_loading,
                s.commits_loading_more,
                has_uncommitted,
                staged,
                unstaged_non_conflict,
                untracked,
                conflict_paths.len(),
                s.split_graph_detail,
                s.loading,
            )
        };

        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();
        let graph_width = self.graph_layout.column_width;
        let branch_filter_label = match (&branch_filter, &current_branch) {
            (None, _) => "全部分支".to_string(),
            (Some(b), Some(cur)) if b == cur => format!("当前：{cur}"),
            (Some(b), _) => b.clone(),
        };

        // ====================================================================
        // 顶部 40px 工具栏
        // ====================================================================
        let has_branch_filter = branch_filter.is_some();
        let view_branch_open = cx.entity().clone();
        let view_branch_content = cx.entity().clone();
        let branch_popover = Popover::new("graph-branch-filter-popover")
            .anchor(Anchor::TopLeft)
            .open(self.branch_menu_open)
            .on_open_change(move |open, window, cx| {
                let next = *open;
                view_branch_open.update(cx, |v, cx| {
                    v.branch_menu_open = next;
                    if next {
                        v.branch_filter_input.update(cx, |s, cx| {
                            s.set_value("", window, cx);
                            s.focus(window, cx);
                        });
                    }
                    cx.notify();
                });
            })
            .trigger(
                Button::new("graph-branch-filter-trigger")
                    .label(branch_filter_label)
                    .icon(semantic::GIT_BRANCH)
                    .outline()
                    .tooltip("按分支筛选提交图谱")
                    .when(has_branch_filter, |b| b.text_color(p.accent)),
            )
            .content(move |_pop_state, _window, cx| {
                let self_entity = view_branch_content.clone();
                view_branch_content
                    .read(cx)
                    .render_branch_dropdown_content(self_entity, cx)
            });

        let state_remotes = self.state.clone();
        let state_refresh = self.state.clone();
        let view_locate = cx.entity().clone();
        let view_toggle_detail = cx.entity().clone();
        let show_detail = self.show_detail_panel;

        let count_label = if commits_total > commits_len {
            format!("{commits_len} / {commits_total}")
        } else {
            format!("{commits_len} 提交")
        };

        let toolbar = div()
            .w_full()
            .h(px(GRAPH_TOOLBAR_HEIGHT))
            .px(px(12.0))
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                h_flex()
                    .gap(px(6.0))
                    .items_center()
                    .min_w_0()
                    .child(branch_popover)
                    .child(
                        div()
                            .id("graph-toggle-remotes-btn")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(FONT_SIZE_SM))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .when(include_remotes, |d| {
                                d.bg(p.renamed_bg)
                                    .border_color(with_alpha(p.renamed, 0.45))
                                    .text_color(p.renamed)
                                    .font_weight(gpui::FontWeight::MEDIUM)
                            })
                            .when(!include_remotes, |d| {
                                d.bg(p.bg)
                                    .border_color(p.border)
                                    .text_color(p.muted)
                                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                            })
                            .tooltip(text_tooltip(if include_remotes {
                                "当前已包含远端分支，点击隐藏"
                            } else {
                                "点击在图谱中显示远端分支"
                            }))
                            .on_click(move |_ev, _window, cx| {
                                state_remotes.update(cx, |s, cx| {
                                    s.set_graph_include_remotes(!include_remotes, cx);
                                });
                            })
                            .child(icon(semantic::GLOBE).size(px(14.0)))
                            .child("远端"),
                    )
                    .child(
                        div()
                            .id("graph-locate-head-btn")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.bg)
                            .text_color(p.muted)
                            .text_size(px(FONT_SIZE_SM))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .hover(move |s| s.bg(p.hover).text_color(p.text))
                            .tooltip(text_tooltip("滚动定位并选中当前 HEAD 提交"))
                            .on_click(move |_ev, _window, cx| {
                                view_locate.update(cx, |v, cx| {
                                    v.locate_head(cx);
                                });
                            })
                            .child(icon(semantic::CROSSHAIR).size(px(14.0)).text_color(p.accent))
                            .child("定位 HEAD"),
                    )
                    .child(
                        div()
                            .id("graph-refresh-btn")
                            .h(px(28.0))
                            .w(px(28.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.bg)
                            .text_color(p.muted)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .flex_shrink_0()
                            .hover(move |s| s.bg(p.hover).text_color(p.text))
                            .tooltip(text_tooltip("刷新提交图谱"))
                            .on_click(move |_ev, _window, cx| {
                                if loading_busy || commits_loading {
                                    return;
                                }
                                state_refresh.update(cx, |s, cx| {
                                    s.refresh_status(false, cx);
                                    s.load_commits(
                                        DEFAULT_COMMITS_PAGE_SIZE,
                                        0,
                                        LoadCommitsOptions::default(),
                                        cx,
                                    );
                                });
                            })
                            .child(icon(if commits_loading {
                                semantic::LOADER_SPIN
                            } else {
                                semantic::REFRESH
                            }).size(px(14.0))),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(8.0))
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div().w(px(256.0)).child(
                            Input::new(&self.search_input)
                                .cleanable(true)
                                .prefix(icon(semantic::SEARCH).size(px(14.0)).text_color(p.faint)),
                        ),
                    )
                    .child(
                        div()
                            .min_w(px(74.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(6.0))
                            .font_family(mono_font.clone())
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.faint)
                            .when(commits_loading || commits_loading_more, |d| {
                                d.child(
                                    icon(semantic::LOADER_SPIN)
                                        .size(px(14.0))
                                        .text_color(p.accent),
                                )
                            })
                            .child(count_label),
                    )
                    .child(
                        div()
                            .id("graph-toggle-detail-panel-btn")
                            .h(px(28.0))
                            .w(px(28.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .when(show_detail, |d| {
                                d.bg(p.select)
                                    .border_color(with_alpha(p.accent_em, 0.45))
                                    .text_color(p.accent)
                            })
                            .when(!show_detail, |d| {
                                d.bg(p.bg)
                                    .border_color(p.border)
                                    .text_color(p.muted)
                                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                            })
                            .tooltip(text_tooltip(if show_detail {
                                "隐藏底部提交检视面板"
                            } else {
                                "展开底部提交检视面板"
                            }))
                            .on_click(move |_ev, _window, cx| {
                                view_toggle_detail.update(cx, |v, cx| {
                                    v.show_detail_panel = !v.show_detail_panel;
                                    cx.notify();
                                });
                            })
                            .child(
                                icon(if show_detail {
                                    semantic::PANEL_BOTTOM_CLOSE
                                } else {
                                    semantic::PANEL_BOTTOM
                                })
                                .size(px(14.0)),
                            ),
                    ),
            );

        // ====================================================================
        // 表头（24px）
        // ====================================================================
        let header_row = div()
            .w_full()
            .h(px(GRAPH_HEADER_HEIGHT))
            .px(px(12.0))
            .bg(with_alpha(p.panel, 0.70))
            .border_b_1()
            .border_color(p.border_muted)
            .flex_shrink_0()
            .flex()
            .items_center()
            .text_size(px(FONT_SIZE_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(p.faint)
            .child(div().w(px(graph_width)).pl(px(4.0)).flex_shrink_0().child("图谱"))
            .child(div().flex_1().min_w_0().pr(px(12.0)).child("提交说明 / 引用"))
            .child(div().w(px(112.0)).flex_shrink_0().child("作者"))
            .child(div().w(px(80.0)).flex_shrink_0().text_right().child("时间"))
            .child(
                div()
                    .w(px(78.0))
                    .flex_shrink_0()
                    .text_right()
                    .pr(px(4.0))
                    .child("SHA"),
            );

        // ====================================================================
        // 虚拟列表区域（uniform_list 定高 30px）
        // ====================================================================
        let row_offset = usize::from(has_uncommitted_row);
        let total_rows = commits_len + row_offset;
        let view_for_list = cx.entity().clone();
        let state_for_list = self.state.clone();
        let layout_snapshot = self.graph_layout.clone();
        let mono_for_list = mono_font.clone();

        let list_body: AnyElement = if commits_len == 0 {
            let state_reset = self.state.clone();
            let view_reset = cx.entity().clone();
            let has_filters = !state_search_query.trim().is_empty() || has_branch_filter;
            div()
                .flex_1()
                .min_h_0()
                .py(px(64.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_color(p.faint)
                .child(if commits_loading {
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(semantic::LOADER_SPIN).size(px(24.0)).text_color(p.accent))
                        .child(
                            div()
                                .text_size(px(FONT_SIZE_SM))
                                .text_color(p.muted)
                                .child("正在加载提交图谱…"),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(semantic::GIT_COMMIT).size(px(36.0)).opacity(0.6))
                        .child(div().text_size(px(FONT_SIZE_SM)).child(
                            if !state_search_query.trim().is_empty() {
                                format!("未找到匹配 “{}” 的提交记录", state_search_query.trim())
                            } else {
                                "暂无提交历史记录".to_string()
                            },
                        ))
                        .when(has_filters, |d| {
                            d.child(
                                Button::new("graph-reset-filters-btn")
                                    .label("重置筛选条件")
                                    .outline()
                                    .on_click(move |_ev, window, cx| {
                                        view_reset.update(cx, |v, cx| {
                                            v.search_input
                                                .update(cx, |inp, cx| inp.set_value("", window, cx));
                                            v.dispatch_search_now(String::new(), cx);
                                        });
                                        state_reset.update(cx, |s, cx| {
                                            s.set_graph_branch_filter(None, cx);
                                        });
                                    }),
                            )
                        })
                        .into_any_element()
                })
                .into_any_element()
        } else {
            let view_key = cx.entity().clone();
            div()
                .id("graph-list-wrapper")
                .relative()
                .flex_1()
                .min_h_0()
                .track_focus(&self.list_focus_handle)
                .on_key_down(move |ev, _window, cx| {
                    let key = ev.keystroke.key.as_str();
                    if matches!(key, "up" | "down" | "home" | "end") {
                        view_key.update(cx, |v, cx| {
                            v.handle_list_key_down(key, cx);
                        });
                    }
                })
                .child(
                    uniform_list("commit-graph-uniform-list", total_rows, move |range, window, cx| {
                        let (items, trigger_load_more) = {
                            let view_ref = view_for_list.read(cx);
                            let copied_sha_snapshot = view_ref.copied_sha.clone();
                            let last_load_len = view_ref.last_load_more_len;
                            let st = state_for_list.read(cx);
                            let row_p = theme::palette(st.theme);
                            let current_b = st.current_branch.as_deref();
                            let repo_info_ref = st.repo_info.as_ref();
                            let selected_sha = st.selected_commit.as_ref().map(|c| c.sha.as_str());

                            // 仅记录触发长度，等离开 `cx` 不可变借用作用域后再 `window.defer`
                            let trigger_load_more = (range.end + LOAD_MORE_THRESHOLD_ROWS
                                >= total_rows
                                && st.commits_has_more
                                && !st.commits_loading_more
                                && !st.commits_loading
                                && last_load_len != st.commits.len())
                            .then_some(st.commits.len());

                            // 构建分支与标签元数据查找表（仅针对可见范围计算 Ref 药丸）
                            let mut local_branch_meta: HashMap<String, &BranchItem> = HashMap::new();
                            if let Some(ref bl) = st.branches {
                                for item in &bl.local_branch_items {
                                    local_branch_meta.insert(item.name.clone(), item);
                                }
                            }
                            let mut tag_meta: HashMap<String, &TagItem> = HashMap::new();
                            for t in &st.tags {
                                tag_meta.insert(t.name.clone(), t);
                            }

                            let mut items: Vec<AnyElement> = Vec::with_capacity(range.len());

                            for row_idx in range {
                            if has_uncommitted_row && row_idx == 0 {
                                let st_changes = state_for_list.clone();
                                let uncommitted_el = div()
                                    .id("commit-row-uncommitted")
                                    .w_full()
                                    .h(px(ROW_HEIGHT))
                                    .px(px(12.0))
                                    .flex()
                                    .items_center()
                                    .bg(with_alpha(row_p.modified_bg, 0.40))
                                    .hover(move |s| s.bg(with_alpha(row_p.modified_bg, 0.75)))
                                    .border_b_1()
                                    .border_color(with_alpha(row_p.border_muted, 0.80))
                                    .text_size(px(FONT_SIZE_GRAPH))
                                    .cursor_pointer()
                                    .tooltip(text_tooltip(
                                        "点击前往「源代码管理」视图查看与提交当前工作区更改",
                                    ))
                                    .on_click(move |_ev, _window, cx| {
                                        st_changes.update(cx, |s, cx| {
                                            s.set_active_view(ActiveView::Changes, cx);
                                        });
                                    })
                                    .child(render_uncommitted_graph_cell(&layout_snapshot, &row_p))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .mr(px(12.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(RADIUS_SM))
                                                    .bg(row_p.modified_bg)
                                                    .border_1()
                                                    .border_color(with_alpha(row_p.modified, 0.40))
                                                    .text_color(row_p.modified)
                                                    .text_size(px(FONT_SIZE_XS))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .flex_shrink_0()
                                                    .child(icon(semantic::FILE_EDIT).size(px(12.0)))
                                                    .child("未提交的更改"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .font_family(mono_for_list.clone())
                                                    .text_size(px(FONT_SIZE_XS))
                                                    .overflow_hidden()
                                                    .when(staged_cnt > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .bg(row_p.added_bg)
                                                                .text_color(row_p.added)
                                                                .flex_shrink_0()
                                                                .child(format!("+{staged_cnt} 暂存")),
                                                        )
                                                    })
                                                    .when(unstaged_cnt > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .bg(row_p.modified_bg)
                                                                .text_color(row_p.modified)
                                                                .flex_shrink_0()
                                                                .child(format!("~{unstaged_cnt} 修改")),
                                                        )
                                                    })
                                                    .when(untracked_cnt > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .bg(with_alpha(row_p.added_bg, 0.60))
                                                                .text_color(row_p.added)
                                                                .flex_shrink_0()
                                                                .child(format!("?{untracked_cnt} 未跟踪")),
                                                        )
                                                    })
                                                    .when(conflicted_cnt > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .bg(row_p.conflict_bg)
                                                                .text_color(row_p.conflict)
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .flex_shrink_0()
                                                                .child(format!("!{conflicted_cnt} 冲突")),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_size(px(FONT_SIZE_XS))
                                            .text_color(row_p.modified)
                                            .flex_shrink_0()
                                            .child("前往源代码管理")
                                            .child(icon(semantic::ARROW_RIGHT).size(px(12.0))),
                                    )
                                    .into_any_element();
                                items.push(uncommitted_el);
                                continue;
                            }

                            let commit_idx = row_idx - row_offset;
                            let Some(commit) = st.commits.get(commit_idx) else {
                                continue;
                            };
                            let commit_owned = commit.clone();
                            let is_selected = selected_sha == Some(commit.sha.as_str());
                            let is_head = layout_snapshot.head_index == Some(commit_idx)
                                || repo_info_ref
                                    .and_then(|r| r.head_commit_sha.as_deref())
                                    .is_some_and(|sha| sha == commit.sha)
                                || commit.refs.iter().any(|r| r.is_head);
                            let is_merge = commit.parent_shas.len() > 1;
                            let node_lane_color = lane_color(commit.lane, &row_p);
                            let ref_badges = normalize_commit_refs(
                                commit,
                                current_b,
                                repo_info_ref,
                                &local_branch_meta,
                                &tag_meta,
                            );

                            let is_copied = copied_sha_snapshot.as_deref() == Some(commit.sha.as_str());
                            let commit_click = commit_owned.clone();
                            let commit_copy = commit_owned.clone();
                            let commit_menu = commit_owned.clone();
                            let st_click = state_for_list.clone();
                            let view_click = view_for_list.clone();
                            let view_copy = view_for_list.clone();
                            let st_menu = state_for_list.clone();
                            let cur_branch_menu = st.current_branch.clone();
                            let focus_on_click = view_ref.list_focus_handle.clone();
                            let full_time_tip = format_absolute_time(commit.timestamp);
                            let author_tip = format!("{} <{}>", commit.author_name, commit.author_email);
                            let sha_btn_tip = format!("点击复制完整 SHA ({})", commit.sha);

                            let row_el = div()
                                .id(SharedString::from(format!("commit-row-{}", commit.sha)))
                                .relative()
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .px(px(12.0))
                                .flex()
                                .items_center()
                                .text_size(px(FONT_SIZE_GRAPH))
                                .cursor_pointer()
                                .when(is_selected, |d| d.bg(row_p.select).text_color(row_p.text))
                                .when(!is_selected, |d| {
                                    d.text_color(row_p.muted)
                                        .hover(move |s| s.bg(with_alpha(row_p.hover, 0.70)))
                                })
                                .on_click(move |ev, window, cx| {
                                    window.focus(&focus_on_click, cx);
                                    let target = commit_click.clone();
                                    let expand = ev.click_count() >= 2;
                                    st_click.update(cx, |s, cx| {
                                        s.select_commit(Some(target), None, cx);
                                    });
                                    if expand {
                                        view_click.update(cx, |v, cx| {
                                            v.show_detail_panel = true;
                                            cx.notify();
                                        });
                                    }
                                })
                                .context_menu(move |menu: PopupMenu, _window, _cx| {
                                    let c = commit_menu.clone();
                                    let st_checkout = st_menu.clone();
                                    let st_branch = st_menu.clone();
                                    let st_tag = st_menu.clone();
                                    let st_cp = st_menu.clone();
                                    let st_rev = st_menu.clone();
                                    let st_soft = st_menu.clone();
                                    let st_mixed = st_menu.clone();
                                    let st_hard = st_menu.clone();
                                    let st_copy_full = st_menu.clone();
                                    let st_copy_short = st_menu.clone();
                                    let st_copy_msg = st_menu.clone();
                                    let branch_for_hard = cur_branch_menu.clone();

                                    let sha_checkout = c.sha.clone();
                                    let c_branch = c.clone();
                                    let c_tag = c.clone();
                                    let sha_cp = c.sha.clone();
                                    let sha_rev = c.sha.clone();
                                    let sha_soft = c.sha.clone();
                                    let sha_mixed = c.sha.clone();
                                    let c_hard = c.clone();
                                    let sha_full = c.sha.clone();
                                    let short_for_full = c.short_sha.clone();
                                    let short_only = c.short_sha.clone();
                                    let msg_copy = if c.message.is_empty() {
                                        c.summary.clone()
                                    } else {
                                        c.message.clone()
                                    };

                                    menu.min_w(px(232.0))
                                        .item(
                                            PopupMenuItem::new("检出此提交 (游离 HEAD)")
                                                .icon(semantic::GIT_COMMIT)
                                                .on_click(move |_ev, _window, cx| {
                                                    let sha = sha_checkout.clone();
                                                    st_checkout.update(cx, |s, cx| {
                                                        s.checkout_commit(sha, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("从此提交创建分支…")
                                                .icon(semantic::GIT_BRANCH)
                                                .on_click(move |_ev, window, cx| {
                                                    open_create_branch_dialog(
                                                        st_branch.clone(),
                                                        c_branch.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("在此创建标签 (Tag)…")
                                                .icon(semantic::TAG)
                                                .on_click(move |_ev, window, cx| {
                                                    open_create_tag_dialog(
                                                        st_tag.clone(),
                                                        c_tag.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("遴选此提交 (Cherry-pick)")
                                                .icon(semantic::GIT_PULL_REQUEST)
                                                .on_click(move |_ev, _window, cx| {
                                                    let sha = sha_cp.clone();
                                                    st_cp.update(cx, |s, cx| {
                                                        s.cherry_pick_commit(sha, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("还原此提交 (Revert)")
                                                .icon(semantic::UNDO)
                                                .on_click(move |_ev, _window, cx| {
                                                    let sha = sha_rev.clone();
                                                    st_rev.update(cx, |s, cx| {
                                                        s.revert_commit(sha, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("重置当前分支到此提交 (Soft)")
                                                .icon(semantic::HISTORY)
                                                .on_click(move |_ev, _window, cx| {
                                                    let sha = sha_soft.clone();
                                                    st_soft.update(cx, |s, cx| {
                                                        s.reset_to_commit(sha, ResetMode::Soft, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("重置当前分支到此提交 (Mixed)")
                                                .icon(semantic::ROTATE_CCW)
                                                .on_click(move |_ev, _window, cx| {
                                                    let sha = sha_mixed.clone();
                                                    st_mixed.update(cx, |s, cx| {
                                                        s.reset_to_commit(sha, ResetMode::Mixed, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("重置当前分支到此提交 (Hard)…")
                                                .icon(semantic::ALERT_TRIANGLE)
                                                .danger()
                                                .on_click(move |_ev, window, cx| {
                                                    open_hard_reset_alert(
                                                        st_hard.clone(),
                                                        c_hard.clone(),
                                                        branch_for_hard.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("复制完整 SHA")
                                                .icon(semantic::COPY)
                                                .on_click(move |_ev, _window, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        sha_full.clone(),
                                                    ));
                                                    let msg = format!(
                                                        "已复制完整 SHA：{short_for_full}"
                                                    );
                                                    st_copy_full.update(cx, |s, cx| {
                                                        s.show_notice(NoticeKind::Info, msg, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("复制短 SHA")
                                                .icon(semantic::COPY)
                                                .on_click(move |_ev, _window, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        short_only.clone(),
                                                    ));
                                                    let msg = format!("已复制短 SHA：{short_only}");
                                                    st_copy_short.update(cx, |s, cx| {
                                                        s.show_notice(NoticeKind::Info, msg, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("复制提交说明")
                                                .icon(semantic::COPY)
                                                .on_click(move |_ev, _window, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        msg_copy.clone(),
                                                    ));
                                                    st_copy_msg.update(cx, |s, cx| {
                                                        s.show_notice(
                                                            NoticeKind::Info,
                                                            "已复制提交说明到剪贴板",
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                })
                                // 底部极细分隔线（不遮挡左侧拓扑轨道）
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(12.0 + graph_width))
                                        .right_0()
                                        .bottom_0()
                                        .h(px(1.0))
                                        .bg(with_alpha(row_p.border_muted, 0.40)),
                                )
                                // 选中态左侧 2px 强调条
                                .when(is_selected, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .top_0()
                                            .bottom_0()
                                            .w(px(2.0))
                                            .bg(row_p.accent_em),
                                    )
                                })
                                // 左侧矢量拓扑画布单元
                                .child(render_graph_cell(
                                    &layout_snapshot,
                                    commit_idx,
                                    commit,
                                    is_head,
                                    is_selected,
                                    has_uncommitted_row,
                                    &row_p,
                                ))
                                // Ref 徽章 + Merge 图标 + 提交摘要
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .pr(px(12.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .overflow_hidden()
                                        .children(ref_badges.iter().enumerate().map(|(bi, b)| {
                                            let badge_id = SharedString::from(format!(
                                                "commit-ref-{}-{bi}-{}",
                                                commit.sha, b.label
                                            ));
                                            Self::render_ref_badge(
                                                badge_id,
                                                b,
                                                node_lane_color,
                                                &row_p,
                                                mono_for_list.clone(),
                                            )
                                        }))
                                        .when(is_merge, |d| {
                                            d.child(
                                                icon(semantic::GIT_MERGE)
                                                    .size(px(12.0))
                                                    .text_color(row_p.faint)
                                                    .flex_shrink_0(),
                                            )
                                        })
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(if is_selected {
                                                    row_p.text
                                                } else {
                                                    with_alpha(row_p.text, 0.90)
                                                })
                                                .font_weight(if is_selected {
                                                    gpui::FontWeight::MEDIUM
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .child(commit.summary.clone()),
                                        ),
                                )
                                // 作者姓名
                                .child(
                                    div()
                                        .id(SharedString::from(format!("commit-author-{}", commit.sha)))
                                        .w(px(112.0))
                                        .pr(px(8.0))
                                        .flex_shrink_0()
                                        .truncate()
                                        .text_size(px(FONT_SIZE_SM))
                                        .text_color(row_p.muted)
                                        .tooltip(text_tooltip(author_tip))
                                        .child(commit.author_name.clone()),
                                )
                                // 相对时间
                                .child(
                                    div()
                                        .id(SharedString::from(format!("commit-time-{}", commit.sha)))
                                        .w(px(80.0))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_size(px(FONT_SIZE_SM))
                                        .text_color(row_p.faint)
                                        .tooltip(text_tooltip(full_time_tip))
                                        .child(format_relative_time(commit.timestamp, false)),
                                )
                                // 行尾短 SHA 复制按钮
                                .child(
                                    div()
                                        .w(px(78.0))
                                        .pl(px(8.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "commit-sha-btn-{}",
                                                    commit.sha
                                                )))
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(RADIUS_SM))
                                                .bg(with_alpha(row_p.panel, 0.80))
                                                .border_1()
                                                .border_color(gpui::rgba(0x00000000))
                                                .hover(move |s| {
                                                    s.border_color(with_alpha(
                                                        row_p.accent_em,
                                                        0.60,
                                                    ))
                                                    .text_color(row_p.text)
                                                })
                                                .font_family(mono_for_list.clone())
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(row_p.muted)
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .cursor_pointer()
                                                .tooltip(text_tooltip(sha_btn_tip))
                                                .on_click(move |_ev, _window, cx| {
                                                    cx.stop_propagation();
                                                    let c = commit_copy.clone();
                                                    view_copy.update(cx, |v, cx| {
                                                        v.copy_commit_sha_inline(&c, cx);
                                                    });
                                                })
                                                .child(
                                                    icon(if is_copied {
                                                        semantic::CHECK
                                                    } else {
                                                        semantic::COPY
                                                    })
                                                    .size(px(10.0))
                                                    .text_color(if is_copied {
                                                        row_p.added
                                                    } else {
                                                        row_p.faint
                                                    }),
                                                )
                                                .child(commit.short_sha.clone()),
                                        ),
                                )
                                .into_any_element();

                                items.push(row_el);
                            }

                            (items, trigger_load_more)
                        };

                        if let Some(trigger_len) = trigger_load_more {
                            let v_defer = view_for_list.clone();
                            let s_defer = state_for_list.clone();
                            window.defer(cx, move |_window, cx| {
                                v_defer.update(cx, |v, _| {
                                    v.last_load_more_len = trigger_len;
                                });
                                s_defer.update(cx, |s, cx| {
                                    s.load_more_commits(COMMITS_BATCH_SIZE, cx);
                                });
                            });
                        }

                        items
                    })
                    .size_full()
                    .track_scroll(&self.list_scroll_handle),
                )
                .into_any_element()
        };

        // 底部 34px 分页加载状态条
        let state_load_more = self.state.clone();
        let footer_bar = (commits_len > 0).then(|| {
            div()
                .w_full()
                .h(px(GRAPH_FOOTER_HEIGHT))
                .flex_shrink_0()
                .border_t_1()
                .border_color(with_alpha(p.border_muted, 0.55))
                .bg(p.bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.faint)
                .child(if commits_loading_more {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_color(p.muted)
                        .child(icon(semantic::LOADER_SPIN).size(px(14.0)).text_color(p.accent))
                        .child("加载更多提交中…")
                        .into_any_element()
                } else if commits_has_more {
                    Button::new("graph-load-more-btn")
                        .label("加载更多历史提交")
                        .icon(semantic::PLUS)
                        .ghost()
                        .text_color(p.accent)
                        .on_click(move |_ev, _window, cx| {
                            state_load_more.update(cx, |s, cx| {
                                s.load_more_commits(COMMITS_BATCH_SIZE, cx);
                            });
                        })
                        .into_any_element()
                } else {
                    div()
                        .child(format!("已显示全部 {commits_len} 个提交"))
                        .into_any_element()
                })
        });

        let graph_pane = div()
            .size_full()
            .min_h(px(150.0))
            .bg(p.bg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header_row)
            .child(list_body)
            .when_some(footer_bar, |d, bar| d.child(bar));

        // 垂直 v_resizable（图谱主区域 + 可折叠 CommitDetailPanelView）
        let initial_detail_h = persisted_detail_height
            .unwrap_or(DEFAULT_DETAIL_PANEL_HEIGHT)
            .clamp(MIN_SPLIT_GRAPH_DETAIL, MAX_SPLIT_GRAPH_DETAIL);
        let detail_view_clone = self.detail_panel.clone();
        let view_resize = cx.entity().clone();
        let state_resize = self.state.clone();

        div()
            .size_full()
            .bg(p.bg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        v_resizable("shunt-split-graph-detail")
                            .with_state(&self.split_resizable_state)
                            .on_resize(move |rs, _window, cx| {
                                let sizes = rs.read(cx).sizes();
                                let Some(detail_px) = sizes.get(1).copied() else {
                                    return;
                                };
                                let raw_h = f32::from(detail_px)
                                    .round()
                                    .clamp(MIN_SPLIT_GRAPH_DETAIL, MAX_SPLIT_GRAPH_DETAIL);
                                let should_persist = view_resize
                                    .read(cx)
                                    .last_persisted_detail_height
                                    .map(|prev| (prev - raw_h).abs() >= 1.0)
                                    .unwrap_or(true);
                                if should_persist {
                                    view_resize.update(cx, |v, _| {
                                        v.last_persisted_detail_height = Some(raw_h);
                                    });
                                    state_resize.update(cx, |s, cx| {
                                        s.set_split_graph_detail(Some(raw_h), cx);
                                    });
                                }
                            })
                            .child(resizable_panel().child(graph_pane))
                            .child(
                                resizable_panel()
                                    .visible(self.show_detail_panel)
                                    .size(px(initial_detail_h))
                                    .size_range(
                                        px(MIN_SPLIT_GRAPH_DETAIL)..px(MAX_SPLIT_GRAPH_DETAIL),
                                    )
                                    .flex_none()
                                    .child(
                                        div()
                                            .size_full()
                                            .overflow_hidden()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .child(detail_view_clone),
                                    ),
                            ),
                    ),
            )
    }
}
