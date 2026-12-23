//! 空态引导页视图 (WelcomeView)
//!
//! 触发时机：`!repo_path || (!repo_info && !loading)`。
//! 仅提供真实本地目录入口（打开本地仓库、扫描工作区文件夹、手动输入路径直达），
//! 以及最近打开仓库列表（最多 8 条、分支药丸、悬浮 `×` 移除、工作区重扫按钮）
//! 与底部快捷键微提示。

use gpui::{
    App, AppContext as _, Context, Entity, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled,
    StyledText, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme, Sizable,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement,
    spinner::Spinner,
    tooltip::Tooltip,
};
use shunt_core::RepositoryInfo;

use crate::icons::{self, semantic};
use crate::state::{DEFAULT_SCAN_MAX_DEPTH, GitAppState};
use crate::theme;

/// 最近打开仓库卡片展示上限
const MAX_WELCOME_REPOS: usize = 8;

/// 打开系统目录选择对话框并打开选中 Git 仓库
fn pick_directory_and_open(state: Entity<GitAppState>, cx: &mut App) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择 Git 仓库文件夹".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = rx.await
            && let Some(dir) = paths.into_iter().next()
        {
            let target = dir.to_string_lossy().to_string();
            let _ = state.update(cx, |s, cx| {
                s.open_repo(target, cx);
            });
        }
    })
    .detach();
}

/// 打开系统目录选择对话框并扫描工作区下所有 Git 仓库（深度 3）
fn pick_directory_and_scan(state: Entity<GitAppState>, cx: &mut App) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择工作区根目录（扫描其下所有 Git 仓库）".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = rx.await
            && let Some(dir) = paths.into_iter().next()
        {
            let root = dir.to_string_lossy().to_string();
            let _ = state.update(cx, |s, cx| {
                s.scan_workspace(Some(root), Some(DEFAULT_SCAN_MAX_DEPTH), cx);
            });
        }
    })
    .detach();
}

/// 空态引导页视图
pub struct WelcomeView {
    state: Entity<GitAppState>,
    manual_path_input: Entity<InputState>,
    _state_sub: Subscription,
    _input_sub: Subscription,
}

impl WelcomeView {
    /// 创建 `WelcomeView` 视图实体（在构造阶段预建 `InputState` 与事件订阅）
    pub fn new(state: Entity<GitAppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let manual_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("或直接输入/粘贴本地 Git 仓库路径（如 D:/Projects/my-app），回车立即打开…")
        });

        let state_sub = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });

        let input_sub = cx.subscribe_in(
            &manual_path_input,
            window,
            |this, _input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.submit_manual_path(window, cx);
                }
                InputEvent::Change => {
                    cx.notify();
                }
                _ => {}
            },
        );

        Self {
            state,
            manual_path_input,
            _state_sub: state_sub,
            _input_sub: input_sub,
        }
    }

    /// 提交手动输入的仓库路径并清空输入框
    fn submit_manual_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.manual_path_input.read(cx).value().to_string();
        let trimmed = raw.trim().to_string();
        let loading = self.state.read(cx).loading;
        if trimmed.is_empty() || loading {
            return;
        }
        self.manual_path_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.state.update(cx, |s, cx| {
            s.open_repo(trimmed, cx);
        });
    }

    /// 渲染单个入口卡片
    fn render_entry_card(
        &self,
        id: &'static str,
        title: String,
        desc_prefix: &'static str,
        code_badge: Option<&'static str>,
        desc_suffix: &'static str,
        icon_name: gpui_kit_assets::IconName,
        icon_bg: gpui::Hsla,
        icon_fg: gpui::Hsla,
        hover_border: gpui::Hsla,
        disabled: bool,
        p: theme::GitPalette,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let group_id = format!("welcome-card-{id}");
        let desc_el = if let Some(badge) = code_badge {
            let full_desc = format!("{desc_prefix}{badge}{desc_suffix}");
            let start = desc_prefix.len();
            let end = start + badge.len();
            StyledText::new(full_desc)
                .with_highlights([(
                    start..end,
                    HighlightStyle {
                        color: Some(p.text),
                        font_weight: Some(FontWeight::MEDIUM),
                        ..Default::default()
                    },
                )])
                .into_any_element()
        } else {
            StyledText::new(format!("{desc_prefix}{desc_suffix}")).into_any_element()
        };

        div()
            .id(id)
            .group(group_id.clone())
            .flex()
            .flex_col()
            .justify_between()
            .flex_1()
            .min_w(px(220.0))
            .overflow_hidden()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(theme::RADIUS_LG))
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .when(disabled, |this| this.opacity(0.5))
            .when(!disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(p.hover).border_color(hover_border))
                    .on_click(move |_ev, window, cx| on_click(window, cx))
            })
            .child(
                div()
                    .w(px(36.0))
                    .h(px(36.0))
                    .rounded(px(theme::RADIUS_MD))
                    .bg(icon_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon(icon_name).size(px(20.0)).text_color(icon_fg)),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .text_size(px(theme::FONT_SIZE_BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(div().min_w_0().truncate().child(title))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(p.faint)
                                    .group_hover(group_id, move |s| s.text_color(icon_fg))
                                    .child(icons::icon(semantic::ARROW_RIGHT).size(px(14.0))),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(theme::FONT_SIZE_SM))
                            .text_color(p.muted)
                            .child(desc_el),
                    ),
            )
    }

    /// 渲染单个最近打开仓库卡片
    fn render_recent_repo_card(
        &self,
        index: usize,
        repo: RepositoryInfo,
        p: theme::GitPalette,
        mono_font: gpui::SharedString,
    ) -> impl IntoElement {
        let group_id = format!("welcome-recent-{index}");
        let card_id = format!("welcome-recent-card-{index}");
        let remove_id = format!("welcome-recent-remove-{index}");
        let path_for_open = repo.path.clone();
        let path_for_remove = repo.path.clone();
        let tooltip_path = repo.path.clone();
        let state_open = self.state.clone();
        let state_remove = self.state.clone();

        div()
            .id(card_id)
            .group(group_id.clone())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(10.0))
            .min_w_0()
            .rounded(px(theme::RADIUS_LG))
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .tooltip(move |w, cx| Tooltip::new(tooltip_path.clone()).build(w, cx))
            .on_click(move |_ev, _window, cx| {
                let target = path_for_open.clone();
                state_open.update(cx, |s, cx| {
                    s.open_repo(target, cx);
                });
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(theme::FONT_SIZE_BASE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(repo.name),
                            )
                            .when_some(repo.current_branch, |this, branch| {
                                this.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink_0()
                                        .max_w(px(140.0))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(theme::RADIUS_SM))
                                        .bg(p.bg)
                                        .border_1()
                                        .border_color(p.border)
                                        .font_family(mono_font.clone())
                                        .text_size(px(theme::FONT_SIZE_XS))
                                        .text_color(p.muted)
                                        .child(
                                            icons::icon(semantic::GIT_BRANCH)
                                                .size(px(10.0))
                                                .text_color(p.accent)
                                                .flex_shrink_0(),
                                        )
                                        .child(div().min_w_0().truncate().child(branch)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font)
                            .text_size(px(theme::FONT_SIZE_XS))
                            .text_color(p.faint)
                            .child(repo.path),
                    ),
            )
            .child(
                div()
                    .id(remove_id)
                    .flex_shrink_0()
                    .p(px(4.0))
                    .rounded(px(theme::RADIUS_SM))
                    .opacity(0.0)
                    .group_hover(group_id, |s| s.opacity(1.0))
                    .text_color(p.faint)
                    .hover(move |s| s.bg(p.deleted_bg).text_color(p.deleted))
                    .tooltip(|w, cx| Tooltip::new("从历史列表移除").build(w, cx))
                    .on_click(move |_ev, _window, cx| {
                        cx.stop_propagation();
                        let target = path_for_remove.clone();
                        state_remove.update(cx, |s, cx| {
                            s.remove_repository(target, cx);
                        });
                    })
                    .child(icons::icon(semantic::CLOSE).size(px(14.0))),
            )
    }

    /// 渲染底部快捷键微提示中的单个键帽说明
    fn render_shortcut_hint(
        key_label: &'static str,
        desc: &'static str,
        p: theme::GitPalette,
        mono_font: gpui::SharedString,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(theme::RADIUS_SM))
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.border)
                    .font_family(mono_font)
                    .text_size(px(theme::FONT_SIZE_XS))
                    .text_color(p.muted)
                    .child(key_label),
            )
            .child(desc)
    }
}

impl Render for WelcomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mode, repositories, workspace_root, loading, scanning) = {
            let s = self.state.read(cx);
            (
                s.theme,
                s.repositories.clone(),
                s.workspace_root.clone(),
                s.loading,
                s.scanning,
            )
        };
        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();
        let manual_value = self.manual_path_input.read(cx).value().to_string();
        let submit_disabled = loading || manual_value.trim().is_empty();

        let mut accent_hover_border = p.accent_em;
        accent_hover_border.a = 0.50;
        let mut added_hover_border = p.added;
        added_hover_border.a = 0.50;

        let recent_total = repositories.len();
        let recent_slice: Vec<RepositoryInfo> =
            repositories.into_iter().take(MAX_WELCOME_REPOS).collect();

        let state_open_card = self.state.clone();
        let state_scan_card = self.state.clone();

        div()
            .id("welcome-view-root")
            .flex_1()
            .size_full()
            .overflow_y_scrollbar()
            .bg(p.bg)
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.0))
            .py(px(40.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(768.0))
                    .my_auto()
                    .flex()
                    .flex_col()
                    .gap(px(32.0))
                    .child(
                        // 1. 头部品牌标识
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.0))
                            .child(icons::brand_icon().size(px(56.0)))
                            .child(
                                div()
                                    .text_size(px(theme::FONT_SIZE_WELCOME_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child("欢迎使用 Shunt"),
                            )
                            .child(
                                div()
                                    .max_w(px(640.0))
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(2.0))
                                    .text_center()
                                    .text_size(px(theme::FONT_SIZE_BASE))
                                    .text_color(p.muted)
                                    .child("高性能本地 Git 桌面工作台")
                                    .child(
                                        div()
                                            .w_full()
                                            .text_center()
                                            .child("原生支持 VS Code 风格 Compact Folders 文件树、圆角拓扑提交图谱、分栏 Diff 与冲突可视化解决。"),
                                    ),
                            ),
                    )
                    .child(
                        // 2. 核心快捷入口卡片（仅保留真实目录入口）
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap(px(12.0))
                            .child(self.render_entry_card(
                                "open-local-repo",
                                "打开本地仓库".to_string(),
                                "通过系统目录选择器定位任意包含 ",
                                Some(".git"),
                                " 的项目目录。",
                                semantic::FOLDER_OPEN,
                                p.select,
                                p.accent,
                                accent_hover_border,
                                loading,
                                p,
                                move |_window, cx| {
                                    pick_directory_and_open(state_open_card.clone(), cx);
                                },
                            ))
                            .child(self.render_entry_card(
                                "scan-workspace",
                                if scanning {
                                    "正在扫描工作区…".to_string()
                                } else {
                                    "扫描工作区文件夹".to_string()
                                },
                                "自动递归发现工作区目录下的所有 Git 项目，一键建立多仓库切换列表。",
                                None,
                                "",
                                semantic::FOLDER_SEARCH,
                                p.added_bg,
                                p.added,
                                added_hover_border,
                                scanning,
                                p,
                                move |_window, cx| {
                                    pick_directory_and_scan(state_scan_card.clone(), cx);
                                },
                            )),
                    )
                    .child(
                        // 3. 手动输入路径直达栏
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .p(px(8.0))
                            .rounded(px(theme::RADIUS_LG))
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(mono_font.clone())
                                    .child(
                                        Input::new(&self.manual_path_input)
                                            .bordered(true)
                                            .focus_bordered(true),
                                    ),
                            )
                            .child(
                                div()
                                    .id("welcome-manual-open-btn")
                                    .flex_shrink_0()
                                    .px(px(16.0))
                                    .py(px(6.0))
                                    .rounded(px(theme::RADIUS_MD))
                                    .bg(p.accent_em)
                                    .text_size(px(theme::FONT_SIZE_BASE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(gpui::rgb(0xFFFFFF))
                                    .when(submit_disabled, |this| this.opacity(0.4))
                                    .when(!submit_disabled, |this| {
                                        this.cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _ev, window, cx| {
                                                this.submit_manual_path(window, cx);
                                            }))
                                    })
                                    .child("打开路径"),
                            ),
                    )
                    .when(recent_total > 0, |this| {
                        // 4. 最近打开仓库列表（最多 8 条，两列网格）
                        let state_rescan = self.state.clone();
                        let rescan_root = workspace_root.clone();
                        let mut rows = Vec::new();
                        let mut iter = recent_slice.into_iter().enumerate();
                        while let Some((i1, r1)) = iter.next() {
                            let row = if let Some((i2, r2)) = iter.next() {
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.render_recent_repo_card(
                                                i1,
                                                r1,
                                                p,
                                                mono_font.clone(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.render_recent_repo_card(
                                                i2,
                                                r2,
                                                p,
                                                mono_font.clone(),
                                            )),
                                    )
                            } else {
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.render_recent_repo_card(
                                                i1,
                                                r1,
                                                p,
                                                mono_font.clone(),
                                            )),
                                    )
                                    .child(div().flex_1().min_w_0())
                            };
                            rows.push(row);
                        }

                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(theme::FONT_SIZE_SM))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.muted)
                                                .child(
                                                    icons::icon(semantic::CLOCK)
                                                        .size(px(14.0)),
                                                )
                                                .child(format!("最近打开 ({recent_total})")),
                                        )
                                        .when_some(rescan_root, |header, root| {
                                            let tooltip_text = format!("重新扫描工作区：{root}");
                                            header.child(
                                                div()
                                                    .id("welcome-rescan-workspace")
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .px(px(8.0))
                                                    .py(px(2.0))
                                                    .rounded(px(theme::RADIUS_SM))
                                                    .text_size(px(theme::FONT_SIZE_SM))
                                                    .text_color(p.muted)
                                                    .when(scanning, |btn| btn.opacity(0.5))
                                                    .when(!scanning, |btn| {
                                                        btn.cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(p.hover).text_color(p.text)
                                                            })
                                                            .on_click(move |_ev, _window, cx| {
                                                                let target = root.clone();
                                                                state_rescan.update(cx, |s, cx| {
                                                                    s.scan_workspace(
                                                                        Some(target),
                                                                        Some(
                                                                            DEFAULT_SCAN_MAX_DEPTH,
                                                                        ),
                                                                        cx,
                                                                    );
                                                                });
                                                            })
                                                    })
                                                    .tooltip(move |w, cx| {
                                                        Tooltip::new(tooltip_text.clone())
                                                            .build(w, cx)
                                                    })
                                                    .child(if scanning {
                                                        Spinner::new()
                                                            .icon(semantic::REFRESH)
                                                            .color(p.muted)
                                                            .with_size(px(12.0))
                                                            .into_any_element()
                                                    } else {
                                                        icons::icon(semantic::REFRESH)
                                                            .size(px(12.0))
                                                            .into_any_element()
                                                    })
                                                    .child("重新扫描工作区"),
                                            )
                                        }),
                                )
                                .child(div().flex().flex_col().gap(px(8.0)).children(rows)),
                        )
                    })
                    .child(
                        // 5. 底部快捷键微提示
                        div()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(p.border_muted)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap_x(px(20.0))
                            .gap_y(px(6.0))
                            .text_size(px(theme::FONT_SIZE_SM))
                            .text_color(p.faint)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(icons::icon(semantic::KEYBOARD).size(px(14.0)))
                                    .child("常用快捷键："),
                            )
                            .child(Self::render_shortcut_hint(
                                "Ctrl+B",
                                "折叠侧边栏",
                                p,
                                mono_font.clone(),
                            ))
                            .child(Self::render_shortcut_hint(
                                "Ctrl+1 / 2",
                                "切换源代码管理 / 图谱",
                                p,
                                mono_font.clone(),
                            ))
                            .child(Self::render_shortcut_hint(
                                "F5",
                                "刷新状态",
                                p,
                                mono_font,
                            )),
                    ),
            )
    }
}
