//! Shunt 主工作台根视图壳（三栏可拖拽布局 + 全局快捷键 + 通知消费 + 焦点静默刷新）

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, Styled, Subscription, Window, actions, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme, ResizablePanelEvent, ResizableState, WindowExt, h_resizable,
    notification::Notification, resizable_panel,
};

use crate::components::error_alert::render_error_alert;
use crate::persistence::{
    MAX_SPLIT_SCM, MAX_SPLIT_SIDEBAR, MIN_SPLIT_SCM, MIN_SPLIT_SIDEBAR,
};
use crate::state::{
    ActiveView, DEFAULT_COMMITS_PAGE_SIZE, GitAppState, LoadCommitsOptions, NoticeKind,
};
use crate::theme;
use crate::views::commit_box::CommitBoxView;
use crate::views::commit_graph::CommitGraphView;
use crate::views::diff_viewer::{DiffViewerMode, DiffViewerView};
use crate::views::header::HeaderView;
use crate::views::sidebar::SidebarView;
use crate::views::status_bar::StatusBarView;
use crate::views::status_panel::StatusPanelView;
use crate::views::welcome::WelcomeView;

actions!(
    shunt_app,
    [ToggleSidebar, SwitchChanges, SwitchHistory, RefreshAll]
);

/// 注册全局工作台快捷键（在 `main` 初始化时调用一次）
pub fn bind_global_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-1", SwitchChanges, None),
        KeyBinding::new("ctrl-2", SwitchHistory, None),
        KeyBinding::new("f5", RefreshAll, None),
        KeyBinding::new("ctrl-shift-r", RefreshAll, None),
    ]);
}

/// Shunt 根工作台视图
pub struct ShuntApp {
    state: Entity<GitAppState>,
    header_view: Entity<HeaderView>,
    status_bar_view: Entity<StatusBarView>,
    welcome_view: Entity<WelcomeView>,
    sidebar_view: Entity<SidebarView>,
    commit_box_view: Entity<CommitBoxView>,
    status_panel_view: Entity<StatusPanelView>,
    workspace_diff_view: Entity<DiffViewerView>,
    commit_graph_view: Entity<CommitGraphView>,
    sidebar_split_state: Entity<ResizableState>,
    scm_split_state: Entity<ResizableState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ShuntApp {
    /// 创建主工作台并初始化文件监听、自动打开最近仓库与窗口事件订阅
    pub fn new(
        state: Entity<GitAppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let header_view = cx.new(|cx| HeaderView::new(state.clone(), window, cx));
        let status_bar_view = cx.new(|cx| StatusBarView::new(state.clone(), cx));
        let welcome_view = cx.new(|cx| WelcomeView::new(state.clone(), window, cx));
        let sidebar_view = cx.new(|cx| SidebarView::new(state.clone(), window, cx));
        let commit_box_view = cx.new(|cx| CommitBoxView::new(state.clone(), window, cx));
        let status_panel_view = cx.new(|cx| StatusPanelView::new(state.clone(), window, cx));
        let workspace_diff_view =
            cx.new(|cx| DiffViewerView::new(state.clone(), DiffViewerMode::Workspace, window, cx));
        let history_diff_view =
            cx.new(|cx| DiffViewerView::new(state.clone(), DiffViewerMode::History, window, cx));
        let commit_graph_view = cx.new(|cx| {
            CommitGraphView::new(state.clone(), history_diff_view.into(), window, cx)
        });

        let sidebar_split_state = cx.new(|_| ResizableState::default());
        let scm_split_state = cx.new(|_| ResizableState::default());
        let focus_handle = cx.focus_handle();

        // 启动文件监听消费循环并自动恢复上次打开的仓库
        state.update(cx, |s, cx| {
            s.start_watching_loop(cx);
            s.bootstrap_initial_repo(cx);
        });

        let mut subscriptions = Vec::new();

        // 订阅全局状态变化：消费 pending_notices 并投递至右上角 Toast
        subscriptions.push(cx.observe_in(&state, window, |_this, state, window, cx| {
            let notices = state.update(cx, |s, _| s.drain_notices());
            for notice in notices {
                let notification = match notice.kind {
                    NoticeKind::Success => Notification::success(notice.message),
                    NoticeKind::Info => Notification::info(notice.message),
                    NoticeKind::Warning => Notification::warning(notice.message),
                    NoticeKind::Error => Notification::error(notice.message),
                };
                window.push_notification(notification, cx);
            }
            cx.notify();
        }));

        // 窗口重新聚焦时触发节流静默刷新（文件监听的双保险）
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.state.update(cx, |s, cx| s.on_window_focus(cx));
            }
        }));

        // 监听窗口关闭请求：优雅停止后台文件监听线程
        let close_state = state.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            close_state.update(cx, |s, _| s.shutdown());
            true
        });

        // 持久化左侧侧边栏拖拽宽度
        let state_for_sidebar = state.clone();
        subscriptions.push(cx.subscribe(
            &sidebar_split_state,
            move |_this, split_state, event: &ResizablePanelEvent, cx| {
                if matches!(event, ResizablePanelEvent::Resized) {
                    if let Some(first_w) = split_state.read(cx).sizes().first().copied() {
                        let width: f32 = first_w.into();
                        let clamped = width.clamp(MIN_SPLIT_SIDEBAR, MAX_SPLIT_SIDEBAR);
                        state_for_sidebar.update(cx, |s, cx| {
                            s.set_split_sidebar(clamped, cx);
                        });
                    }
                }
            },
        ));

        // 持久化源代码管理面板（CommitBox/StatusPanel）拖拽宽度
        let state_for_scm = state.clone();
        subscriptions.push(cx.subscribe(
            &scm_split_state,
            move |_this, split_state, event: &ResizablePanelEvent, cx| {
                if matches!(event, ResizablePanelEvent::Resized) {
                    if let Some(first_w) = split_state.read(cx).sizes().first().copied() {
                        let width: f32 = first_w.into();
                        let clamped = width.clamp(MIN_SPLIT_SCM, MAX_SPLIT_SCM);
                        state_for_scm.update(cx, |s, cx| {
                            s.set_split_scm(clamped, cx);
                        });
                    }
                }
            },
        ));

        Self {
            state,
            header_view,
            status_bar_view,
            welcome_view,
            sidebar_view,
            commit_box_view,
            status_panel_view,
            workspace_diff_view,
            commit_graph_view,
            sidebar_split_state,
            scm_split_state,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        self.state.update(cx, |s, cx| s.toggle_sidebar(cx));
    }

    fn on_switch_changes(&mut self, _: &SwitchChanges, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        self.state
            .update(cx, |s, cx| s.set_active_view(ActiveView::Changes, cx));
    }

    fn on_switch_history(&mut self, _: &SwitchHistory, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_focused_input(cx) {
            cx.propagate();
            return;
        }
        self.state
            .update(cx, |s, cx| s.set_active_view(ActiveView::History, cx));
    }

    fn on_refresh_all(&mut self, _: &RefreshAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            if s.repo_path.is_some() && !s.loading && !s.sync_loading {
                s.refresh_status(false, cx);
                s.load_commits(
                    DEFAULT_COMMITS_PAGE_SIZE,
                    0,
                    LoadCommitsOptions::default(),
                    cx,
                );
            }
        });
    }
}

impl Focusable for ShuntApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ShuntApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mode, show_welcome, sidebar_collapsed, active_view, split_sidebar, split_scm) = {
            let s = self.state.read(cx);
            (
                s.theme,
                s.repo_path.is_none() || (s.repo_info.is_none() && !s.loading),
                s.sidebar_collapsed,
                s.active_view,
                s.split_sidebar.clamp(MIN_SPLIT_SIDEBAR, MAX_SPLIT_SIDEBAR),
                s.split_scm.clamp(MIN_SPLIT_SCM, MAX_SPLIT_SCM),
            )
        };
        let p = theme::palette(mode);
        let font_family = cx.theme().font_family.clone();
        let on_toggle_sidebar = cx.listener(Self::on_toggle_sidebar);
        let on_switch_changes = cx.listener(Self::on_switch_changes);
        let on_switch_history = cx.listener(Self::on_switch_history);
        let on_refresh_all = cx.listener(Self::on_refresh_all);
        let error_alert = render_error_alert(&self.state, cx);

        let changes_workspace = h_resizable("scm-workspace-split")
            .with_state(&self.scm_split_state)
            .child(
                resizable_panel()
                    .size(px(split_scm))
                    .size_range(px(MIN_SPLIT_SCM)..px(MAX_SPLIT_SCM))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .size_full()
                            .min_h_0()
                            .overflow_hidden()
                            .bg(p.panel)
                            .child(div().flex_none().child(self.commit_box_view.clone()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(self.status_panel_view.clone()),
                            ),
                    ),
            )
            .child(
                resizable_panel().child(
                    div()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .bg(p.bg)
                        .child(self.workspace_diff_view.clone()),
                ),
            );

        let active_main = match active_view {
            ActiveView::Changes => div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(changes_workspace),
            ActiveView::History => div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(self.commit_graph_view.clone()),
        };

        let main_area = if show_welcome {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(self.welcome_view.clone())
        } else if sidebar_collapsed {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(active_main)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(
                    h_resizable("main-sidebar-split")
                        .with_state(&self.sidebar_split_state)
                        .child(
                            resizable_panel()
                                .size(px(split_sidebar))
                                .size_range(px(MIN_SPLIT_SIDEBAR)..px(MAX_SPLIT_SIDEBAR))
                                .child(
                                    div()
                                        .size_full()
                                        .min_h_0()
                                        .overflow_hidden()
                                        .bg(p.panel)
                                        .child(self.sidebar_view.clone()),
                                ),
                        )
                        .child(resizable_panel().child(active_main)),
                )
        };

        div()
            .id("shunt-root")
            .key_context("ShuntApp")
            .track_focus(&self.focus_handle)
            .on_action(on_toggle_sidebar)
            .on_action(on_switch_changes)
            .on_action(on_switch_history)
            .on_action(on_refresh_all)
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(font_family)
            .bg(p.bg)
            .text_color(p.text)
            .child(div().flex_none().child(self.header_view.clone()))
            .when_some(error_alert, |this, alert| {
                this.child(div().flex_none().child(alert))
            })
            .child(main_area)
            .child(div().flex_none().child(self.status_bar_view.clone()))
    }
}
