//! 44px 顶部工作台导航栏视图 (HeaderView)
//!
//! 三段式高密度布局：
//! - 左侧：品牌小图标与名称、多仓库快速切换 Popover（含搜索框、已打开列表、折叠手动输入路径、打开/扫描入口）、
//!   当前分支状态药丸（游离态 / ahead / behind）、仓库中间态中文警示徽章
//! - 中部：侧边栏折叠开关、源代码管理 / 提交图谱段式切换器（含冲突 `!N` / 变动角标）
//! - 右侧：抓取 / 拉取 / 推送同步按钮（独立加载态与 ahead/behind 高亮）、刷新按钮、Sun/Moon 主题切换

use std::collections::HashSet;

use gpui::{
    Anchor, App, AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder as _, px, radians,
};
use gpui_component::{
    ActiveTheme, Sizable, Size,
    button::Button,
    input::{Input, InputEvent, InputState},
    popover::{Popover, PopoverState},
    scroll::ScrollableElement,
    spinner::Spinner,
    tooltip::Tooltip,
};
use shunt_core::{FileDeltaStatus, RepoState, RepoStatus, RepositoryInfo};

use crate::icons::{self, semantic};
use crate::state::{
    ActiveView, DEFAULT_COMMITS_PAGE_SIZE, DEFAULT_SCAN_MAX_DEPTH, GitAppState,
    LoadCommitsOptions, SyncAction,
};
use crate::theme;

/// 统计冲突文件数（按 path 去重）与工作区总变动数，避免真实冲突在 unstaged/conflicted 重复计数
pub(crate) fn compute_status_counts(status: Option<&RepoStatus>) -> (usize, usize, bool) {
    let Some(status) = status else {
        return (0, 0, false);
    };
    let mut conflict_paths = HashSet::new();
    for item in &status.conflicted {
        conflict_paths.insert(item.path.as_str());
    }
    let mut non_conflict_unstaged = 0usize;
    for item in &status.unstaged {
        if item.status == FileDeltaStatus::Conflicted {
            conflict_paths.insert(item.path.as_str());
        } else {
            non_conflict_unstaged += 1;
        }
    }
    let conflict_count = conflict_paths.len();
    let total_changes =
        status.staged.len() + non_conflict_unstaged + status.untracked.len() + conflict_count;
    (conflict_count, total_changes, status.has_conflicts)
}

/// 获取当前分支的上游元数据 `(upstream, ahead, behind)`
pub(crate) fn current_branch_tracking(s: &GitAppState) -> (Option<String>, usize, usize) {
    let Some(current) = s.current_branch.as_deref() else {
        return (None, 0, 0);
    };
    let Some(branches) = s.branches.as_ref() else {
        return (None, 0, 0);
    };
    branches
        .local_branch_items
        .iter()
        .find(|b| b.name == current)
        .map(|b| (b.upstream.clone(), b.ahead, b.behind))
        .unwrap_or((None, 0, 0))
}

/// 仓库中间态中文警示文案（规格书 3.2）
fn repo_state_label(state: RepoState) -> Option<&'static str> {
    match state {
        RepoState::Clean => None,
        RepoState::Merge => Some("合并中"),
        RepoState::Rebase => Some("变基中"),
        RepoState::CherryPick => Some("遴选中"),
        RepoState::Revert => Some("回滚中"),
    }
}

/// 截取前 7 位短 SHA（按字符切分避免 UTF-8 边界风险）
fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// 打开系统目录选择器并打开仓库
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

/// 打开系统目录选择器并扫描工作区下所有仓库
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

/// 归一化路径比较键（用于在切换器高亮当前激活仓库）
fn paths_match(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let mut out = s.trim().replace("\\\\?\\", "").replace('\\', "/");
        while out.len() > 1 && out.ends_with('/') {
            let bytes = out.as_bytes();
            if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'/' {
                break;
            }
            out.pop();
        }
        #[cfg(windows)]
        {
            out = out.to_ascii_lowercase();
        }
        out
    };
    norm(a) == norm(b)
}

/// 顶部工作台导航栏视图
pub struct HeaderView {
    state: Entity<GitAppState>,
    repo_dropdown_open: bool,
    show_manual_input: bool,
    search_input: Entity<InputState>,
    manual_input: Entity<InputState>,
    _state_sub: Subscription,
    _search_sub: Subscription,
    _manual_sub: Subscription,
}

impl HeaderView {
    /// 创建 `HeaderView` 视图实体（预建搜索与手动路径输入框及事件订阅）
    pub fn new(state: Entity<GitAppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索已打开仓库…"));
        let manual_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴本地仓库绝对路径，回车打开…")
        });

        let state_sub = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });

        let search_sub = cx.subscribe(&search_input, |_this, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        let manual_sub = cx.subscribe_in(
            &manual_input,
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
            repo_dropdown_open: false,
            show_manual_input: false,
            search_input,
            manual_input,
            _state_sub: state_sub,
            _search_sub: search_sub,
            _manual_sub: manual_sub,
        }
    }

    /// 提交手动输入路径并关闭下拉浮层
    fn submit_manual_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.manual_input.read(cx).value().to_string();
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.manual_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.show_manual_input = false;
        self.repo_dropdown_open = false;
        self.state.update(cx, |s, cx| {
            s.open_repo(trimmed, cx);
        });
        cx.notify();
    }

    /// 渲染多仓库快速切换 Popover 内容
    #[allow(clippy::too_many_arguments)]
    fn render_switcher_content(
        _popover_state: &mut PopoverState,
        cx_popover: &mut Context<PopoverState>,
        header: Entity<HeaderView>,
        state: Entity<GitAppState>,
        search_input: Entity<InputState>,
        manual_input: Entity<InputState>,
        p: theme::GitPalette,
        mono_font: gpui::SharedString,
    ) -> impl IntoElement + use<> {
        let popover_entity = cx_popover.entity().clone();
        let (show_manual_input, query, repositories, active_path, loading, scanning) = {
            let h = header.read(cx_popover);
            let s = state.read(cx_popover);
            let q = search_input.read(cx_popover).value().to_string();
            let active = s
                .repo_info
                .as_ref()
                .map(|r| r.path.clone())
                .or_else(|| s.repo_path.clone());
            (
                h.show_manual_input,
                q,
                s.repositories.clone(),
                active,
                s.loading,
                s.scanning,
            )
        };

        let kw = query.trim().to_lowercase();
        let total_repos = repositories.len();
        let filtered_repos: Vec<RepositoryInfo> = if kw.is_empty() {
            repositories
        } else {
            repositories
                .into_iter()
                .filter(|r| {
                    r.name.to_lowercase().contains(&kw) || r.path.to_lowercase().contains(&kw)
                })
                .collect()
        };

        let manual_val = manual_input.read(cx_popover).value().to_string();
        let manual_empty = manual_val.trim().is_empty();

        let search_for_clear = search_input.clone();
        let header_for_manual_toggle = header.clone();
        let manual_for_focus = manual_input.clone();
        let header_for_manual_submit = header.clone();
        let state_for_open = state.clone();
        let popover_for_open = popover_entity.clone();
        let state_for_scan = state.clone();
        let popover_for_scan = popover_entity.clone();

        div()
            .w(px(320.0))
            .flex()
            .flex_col()
            .bg(p.overlay)
            .border_1()
            .border_color(p.border)
            .rounded(px(theme::RADIUS_LG))
            .overflow_hidden()
            .child(
                // 顶部搜索框
                div()
                    .p(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .rounded(px(theme::RADIUS_SM))
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.border)
                            .child(
                                icons::icon(semantic::SEARCH)
                                    .size(px(14.0))
                                    .text_color(p.faint)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&search_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .focus_bordered(false),
                                ),
                            )
                            .when(!query.is_empty(), |this| {
                                this.child(
                                    div()
                                        .id("header-repo-search-clear")
                                        .cursor_pointer()
                                        .text_color(p.faint)
                                        .hover(move |s| s.text_color(p.text))
                                        .tooltip(|w, cx| Tooltip::new("清空搜索").build(w, cx))
                                        .on_click(move |_ev, window, cx| {
                                            search_for_clear.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                                input.focus(window, cx);
                                            });
                                        })
                                        .child(icons::icon(semantic::CLOSE).size(px(12.0))),
                                )
                            }),
                    ),
            )
            .child(
                // 仓库列表（最大高 240px 纵向滚动）
                div()
                    .id("header-repo-switcher-list")
                    .max_h(px(240.0))
                    .overflow_y_scrollbar()
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(filtered_repos.is_empty(), |this| {
                        this.child(
                            div()
                                .px(px(12.0))
                                .py(px(20.0))
                                .text_center()
                                .text_size(px(theme::FONT_SIZE_SM))
                                .text_color(p.faint)
                                .child(if total_repos == 0 {
                                    "暂无历史仓库，可从下方打开或扫描"
                                } else {
                                    "未找到匹配的仓库"
                                }),
                        )
                    })
                    .children(filtered_repos.into_iter().enumerate().map(|(idx, repo)| {
                        let is_active = active_path
                            .as_deref()
                            .is_some_and(|cur| paths_match(cur, &repo.path));
                        let group_id = format!("hdr-repo-item-{idx}");
                        let item_id = format!("hdr-repo-click-{idx}");
                        let remove_id = format!("hdr-repo-remove-{idx}");
                        let open_path = repo.path.clone();
                        let remove_path = repo.path.clone();
                        let tip_path = repo.path.clone();
                        let state_click = state.clone();
                        let state_remove = state.clone();
                        let header_click = header.clone();
                        let popover_click = popover_entity.clone();

                        div()
                            .id(item_id)
                            .group(group_id.clone())
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(theme::RADIUS_SM))
                            .cursor_pointer()
                            .bg(if is_active {
                                p.select
                            } else {
                                gpui::transparent_black()
                            })
                            .when(!is_active, |row| row.hover(move |s| s.bg(p.hover)))
                            .tooltip(move |w, cx| Tooltip::new(tip_path.clone()).build(w, cx))
                            .on_click(move |_ev, window, cx| {
                                header_click.update(cx, |h, cx| {
                                    h.repo_dropdown_open = false;
                                    h.show_manual_input = false;
                                    cx.notify();
                                });
                                popover_click.update(cx, |ps, cx| ps.dismiss(window, cx));
                                if !is_active {
                                    let target = open_path.clone();
                                    state_click.update(cx, |s, cx| s.open_repo(target, cx));
                                }
                            })
                            .child(
                                div()
                                    .w(px(16.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .when(is_active, |slot| {
                                        slot.child(
                                            icons::icon(semantic::CHECK)
                                                .size(px(14.0))
                                                .text_color(p.accent),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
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
                                            .when_some(repo.current_branch, |b, branch| {
                                                b.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .max_w(px(110.0))
                                                        .truncate()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(theme::RADIUS_SM))
                                                        .bg(p.panel)
                                                        .border_1()
                                                        .border_color(p.border)
                                                        .font_family(mono_font.clone())
                                                        .text_size(px(theme::FONT_SIZE_XS))
                                                        .text_color(p.muted)
                                                        .child(branch),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono_font.clone())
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
                                    .tooltip(|w, cx| {
                                        Tooltip::new("从列表移除（不删除磁盘文件）").build(w, cx)
                                    })
                                    .on_click(move |_ev, _window, cx| {
                                        cx.stop_propagation();
                                        let target = remove_path.clone();
                                        state_remove.update(cx, |s, cx| {
                                            s.remove_repository(target, cx);
                                        });
                                    })
                                    .child(icons::icon(semantic::CLOSE).size(px(14.0))),
                            )
                    })),
            )
            .when(show_manual_input, |this| {
                let popover_for_submit = popover_entity.clone();
                this.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.panel)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(mono_font.clone())
                                .child(
                                    Input::new(&manual_input)
                                        .bordered(true)
                                        .focus_bordered(true),
                                ),
                        )
                        .child(
                            div()
                                .id("header-manual-open-submit")
                                .flex_shrink_0()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(theme::RADIUS_SM))
                                .bg(p.accent_em)
                                .text_size(px(theme::FONT_SIZE_SM))
                                .text_color(gpui::rgb(0xFFFFFF))
                                .when(manual_empty, |btn| btn.opacity(0.4))
                                .when(!manual_empty, |btn| {
                                    btn.cursor_pointer()
                                        .hover(|s| s.opacity(0.9))
                                        .on_click(move |_ev, window, cx| {
                                            header_for_manual_submit.update(cx, |h, cx| {
                                                h.submit_manual_path(window, cx);
                                            });
                                            popover_for_submit
                                                .update(cx, |ps, cx| ps.dismiss(window, cx));
                                        })
                                })
                                .child("打开"),
                        ),
                )
            })
            .child(
                // 底部快捷动作区（仅保留真实目录入口）
                div()
                    .p(px(6.0))
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.panel)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("header-action-open-repo")
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(theme::FONT_SIZE_SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .when(loading, |b| b.opacity(0.5))
                                    .when(!loading, |b| {
                                        let header_close = header.clone();
                                        b.cursor_pointer()
                                            .hover(move |s| s.bg(p.hover))
                                            .on_click(move |_ev, window, cx| {
                                                header_close.update(cx, |h, cx| {
                                                    h.repo_dropdown_open = false;
                                                    h.show_manual_input = false;
                                                    cx.notify();
                                                });
                                                popover_for_open
                                                    .update(cx, |ps, cx| ps.dismiss(window, cx));
                                                pick_directory_and_open(state_for_open.clone(), cx);
                                            })
                                    })
                                    .child(
                                        icons::icon(semantic::FOLDER_OPEN)
                                            .size(px(14.0))
                                            .text_color(p.accent),
                                    )
                                    .child("打开本地仓库"),
                            )
                            .child(
                                div()
                                    .id("header-action-scan-workspace")
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(theme::FONT_SIZE_SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .when(scanning, |b| b.opacity(0.5))
                                    .when(!scanning, |b| {
                                        let header_close = header.clone();
                                        b.cursor_pointer()
                                            .hover(move |s| s.bg(p.hover))
                                            .on_click(move |_ev, window, cx| {
                                                header_close.update(cx, |h, cx| {
                                                    h.repo_dropdown_open = false;
                                                    h.show_manual_input = false;
                                                    cx.notify();
                                                });
                                                popover_for_scan
                                                    .update(cx, |ps, cx| ps.dismiss(window, cx));
                                                pick_directory_and_scan(state_for_scan.clone(), cx);
                                            })
                                    })
                                    .child(
                                        icons::icon(semantic::FOLDER_SEARCH)
                                            .size(px(14.0))
                                            .text_color(p.accent),
                                    )
                                    .child(if scanning { "扫描中…" } else { "扫描工作区" }),
                            ),
                    )
                    .child(
                        div()
                            .id("header-action-toggle-manual")
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(theme::RADIUS_SM))
                            .cursor_pointer()
                            .text_size(px(theme::FONT_SIZE_SM))
                            .text_color(p.muted)
                            .hover(move |s| s.bg(p.hover).text_color(p.text))
                            .on_click(move |_ev, window, cx| {
                                let now_open = header_for_manual_toggle.update(cx, |h, cx| {
                                    h.show_manual_input = !h.show_manual_input;
                                    cx.notify();
                                    h.show_manual_input
                                });
                                if now_open {
                                    manual_for_focus.update(cx, |input, cx| {
                                        input.focus(window, cx);
                                    });
                                }
                            })
                            .child(icons::icon(semantic::PLUS).size(px(14.0)))
                            .child("手动输入路径"),
                    ),
            )
    }
}

impl Render for HeaderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            mode,
            active_view,
            repo_info,
            current_branch,
            upstream,
            ahead,
            behind,
            conflict_count,
            total_changes,
            has_conflicts,
            sidebar_collapsed,
            loading,
            sync_loading,
            sync_action,
        ) = {
            let s = self.state.read(cx);
            let (upstream, ahead, behind) = current_branch_tracking(s);
            let (conflicts, total, has_conflicts) = compute_status_counts(s.status.as_ref());
            (
                s.theme,
                s.active_view,
                s.repo_info.clone(),
                s.current_branch.clone(),
                upstream,
                ahead,
                behind,
                conflicts,
                total,
                has_conflicts,
                s.sidebar_collapsed,
                s.loading,
                s.sync_loading,
                s.sync_action,
            )
        };

        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();
        let has_repo = repo_info.is_some();
        let busy = loading || sync_loading;
        let is_open = self.repo_dropdown_open;

        let mut modified_border = p.modified;
        modified_border.a = 0.40;
        let mut conflict_border = p.conflict;
        conflict_border.a = 0.40;
        let mut accent_em_border = p.accent_em;
        accent_em_border.a = 0.45;
        let mut push_active_bg = p.accent_em;
        push_active_bg.a = 0.15;
        let mut push_active_hover_bg = p.accent_em;
        push_active_hover_bg.a = 0.25;
        let mut pull_hover_bg = p.modified;
        pull_hover_bg.a = 0.20;

        let trigger_title = repo_info
            .as_ref()
            .map(|r| format!("当前仓库：{}", r.path))
            .unwrap_or_else(|| "切换或打开本地仓库".to_string());
        let trigger_name = repo_info
            .as_ref()
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "选择仓库…".to_string());

        let header_entity = cx.entity().clone();
        let header_for_toggle = header_entity.clone();
        let state_for_popover = self.state.clone();
        let search_for_popover = self.search_input.clone();
        let manual_for_popover = self.manual_input.clone();
        let search_for_focus = self.search_input.clone();
        let mono_for_popover = mono_font.clone();

        let state_sidebar = self.state.clone();
        let state_changes = self.state.clone();
        let state_history = self.state.clone();
        let state_fetch = self.state.clone();
        let state_pull = self.state.clone();
        let state_push = self.state.clone();
        let state_refresh = self.state.clone();
        let state_theme = self.state.clone();

        div()
            .id("app-header")
            .w_full()
            .h(px(theme::HEADER_HEIGHT))
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .flex_shrink_0()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .child(
                // 左侧区：品牌 + 多仓库切换器 + 分支药丸 + 中间态警示
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_shrink_0()
                            .pr(px(4.0))
                            .child(icons::brand_icon_small().size(px(22.0)))
                            .child(
                                div()
                                    .text_size(px(theme::FONT_SIZE_BASE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child("Shunt"),
                            ),
                    )
                    .child(div().w(px(1.0)).h(px(16.0)).bg(p.border).flex_shrink_0())
                    .child(
                        Popover::new("header-repo-switcher")
                            .anchor(Anchor::TopLeft)
                            .offset(px(6.0))
                            .overlay_closable(true)
                            .p_0()
                            .rounded(px(theme::RADIUS_LG))
                            .overflow_hidden()
                            .open(is_open)
                            .track_focus(&self.search_input.focus_handle(cx))
                            .on_open_change(move |open, window, cx| {
                                let opened = *open;
                                header_for_toggle.update(cx, |h, cx| {
                                    h.repo_dropdown_open = opened;
                                    if !opened {
                                        h.show_manual_input = false;
                                    }
                                    cx.notify();
                                });
                                if opened {
                                    search_for_focus.update(cx, |input, cx| {
                                        input.focus(window, cx);
                                    });
                                }
                            })
                            .trigger(
                                Button::new("header-repo-switcher-btn")
                                    .outline()
                                    .with_size(Size::Small)
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .max_w(px(220.0))
                                    .rounded(px(theme::RADIUS_MD))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_color(p.text)
                                    .tooltip(trigger_title)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .min_w_0()
                                            .child(
                                                icons::icon(semantic::FOLDER_OPEN)
                                                    .size(px(14.0))
                                                    .text_color(p.accent)
                                                    .flex_shrink_0(),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(theme::FONT_SIZE_BASE))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(trigger_name),
                                            )
                                            .child(
                                                icons::icon(semantic::CHEVRON_DOWN)
                                                    .size(px(14.0))
                                                    .text_color(p.muted)
                                                    .flex_shrink_0()
                                                    .when(is_open, |icon| {
                                                        icon.rotate(radians(std::f32::consts::PI))
                                                    }),
                                            ),
                                    ),
                            )
                            .content(move |popover_state, _window, cx_popover| {
                                Self::render_switcher_content(
                                    popover_state,
                                    cx_popover,
                                    header_entity.clone(),
                                    state_for_popover.clone(),
                                    search_for_popover.clone(),
                                    manual_for_popover.clone(),
                                    p,
                                    mono_for_popover.clone(),
                                )
                            }),
                    )
                    .when_some(repo_info.clone(), |left, info| {
                        let branch_text = if info.is_detached {
                            let sha_part = info
                                .head_commit_sha
                                .as_deref()
                                .map(short_sha)
                                .unwrap_or_else(|| "detached".to_string());
                            format!("HEAD @ {sha_part}")
                        } else {
                            current_branch.clone().unwrap_or_else(|| "HEAD".to_string())
                        };
                        let branch_tooltip = if info.is_detached {
                            format!(
                                "游离 HEAD 指向 {}",
                                info.head_commit_sha.as_deref().unwrap_or("")
                            )
                        } else if let Some(up) = upstream.as_deref() {
                            format!(
                                "当前分支 {} → 上游 {up}",
                                current_branch.as_deref().unwrap_or("HEAD")
                            )
                        } else {
                            format!(
                                "当前分支：{}",
                                current_branch.as_deref().unwrap_or("HEAD")
                            )
                        };
                        let state_badge = repo_state_label(info.repo_state);
                        let raw_state = format!("{:?}", info.repo_state).to_uppercase();

                        left.child(
                            div()
                                .id("header-branch-pill")
                                .h(px(28.0))
                                .max_w(px(230.0))
                                .px(px(8.0))
                                .rounded(px(theme::RADIUS_MD))
                                .border_1()
                                .border_color(if info.is_detached {
                                    modified_border
                                } else {
                                    p.border
                                })
                                .bg(if info.is_detached {
                                    p.modified_bg
                                } else {
                                    p.bg
                                })
                                .text_color(if info.is_detached {
                                    p.modified
                                } else {
                                    p.text
                                })
                                .font_family(mono_font.clone())
                                .text_size(px(theme::FONT_SIZE_SM))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .min_w_0()
                                .tooltip(move |w, cx| {
                                    Tooltip::new(branch_tooltip.clone()).build(w, cx)
                                })
                                .child(
                                    icons::icon(semantic::GIT_BRANCH)
                                        .size(px(14.0))
                                        .text_color(if info.is_detached {
                                            p.modified
                                        } else {
                                            p.accent
                                        })
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(branch_text),
                                )
                                .when(ahead > 0 || behind > 0, |pill| {
                                    pill.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .pl(px(4.0))
                                            .border_l_1()
                                            .border_color(p.border)
                                            .flex_shrink_0()
                                            .text_size(px(theme::FONT_SIZE_XS))
                                            .when(ahead > 0, |c| {
                                                c.child(
                                                    div()
                                                        .text_color(p.added)
                                                        .child(format!("↑{ahead}")),
                                                )
                                            })
                                            .when(behind > 0, |c| {
                                                c.child(
                                                    div()
                                                        .text_color(p.modified)
                                                        .child(format!("↓{behind}")),
                                                )
                                            }),
                                    )
                                }),
                        )
                        .when_some(state_badge, |row, label| {
                            let tip = format!(
                                "仓库正处于 {raw_state} 状态，请在源代码管理面板解决冲突或中止"
                            );
                            row.child(
                                div()
                                    .id("header-repo-state-badge")
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px(theme::RADIUS_MD))
                                    .bg(p.conflict_bg)
                                    .border_1()
                                    .border_color(conflict_border)
                                    .text_color(p.conflict)
                                    .text_size(px(theme::FONT_SIZE_XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .flex_shrink_0()
                                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                                    .child(icons::icon(semantic::ALERT_TRIANGLE).size(px(12.0)))
                                    .child(label),
                            )
                        })
                    }),
            )
            .child(
                // 中部区：侧边栏折叠开关 + 源代码管理 / 提交图谱段式切换器
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .when(has_repo, |mid| {
                        let mut active_border = p.accent_em;
                        active_border.a = 0.40;
                        mid.child(
                            div()
                                .id("header-toggle-sidebar")
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(theme::RADIUS_MD))
                                .border_1()
                                .border_color(if sidebar_collapsed {
                                    p.border
                                } else {
                                    active_border
                                })
                                .bg(if sidebar_collapsed { p.bg } else { p.select })
                                .text_color(if sidebar_collapsed {
                                    p.muted
                                } else {
                                    p.accent
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| {
                                    if sidebar_collapsed {
                                        s.bg(p.hover).text_color(p.text)
                                    } else {
                                        s.bg(p.select_hover)
                                    }
                                })
                                .tooltip(move |w, cx| {
                                    Tooltip::new(if sidebar_collapsed {
                                        "展开侧边栏 (Ctrl+B)"
                                    } else {
                                        "折叠侧边栏 (Ctrl+B)"
                                    })
                                    .build(w, cx)
                                })
                                .on_click(move |_ev, _window, cx| {
                                    state_sidebar.update(cx, |s, cx| s.toggle_sidebar(cx));
                                })
                                .child(
                                    icons::icon(if sidebar_collapsed {
                                        semantic::SIDEBAR_OPEN
                                    } else {
                                        semantic::SIDEBAR_CLOSE
                                    })
                                    .size(px(14.0)),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .p(px(2.0))
                            .gap(px(2.0))
                            .bg(p.bg)
                            .rounded(px(theme::RADIUS_MD))
                            .border_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .id("header-view-changes")
                                    .h(px(26.0))
                                    .px(px(12.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(theme::FONT_SIZE_SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .bg(if active_view == ActiveView::Changes {
                                        p.active
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if active_view == ActiveView::Changes {
                                        p.text
                                    } else {
                                        p.muted
                                    })
                                    .when(active_view != ActiveView::Changes, |btn| {
                                        btn.hover(move |s| s.text_color(p.text))
                                    })
                                    .tooltip(|w, cx| {
                                        Tooltip::new("源代码管理视图 (Ctrl+1)").build(w, cx)
                                    })
                                    .on_click(move |_ev, _window, cx| {
                                        state_changes.update(cx, |s, cx| {
                                            s.set_active_view(ActiveView::Changes, cx);
                                        });
                                    })
                                    .child(icons::icon(semantic::FILE_DIFF).size(px(14.0)))
                                    .child("源代码管理")
                                    .when(has_conflicts, |btn| {
                                        let count = if conflict_count > 0 {
                                            conflict_count
                                        } else {
                                            total_changes
                                        };
                                        btn.child(
                                            div()
                                                .px(px(6.0))
                                                .rounded(px(theme::RADIUS_FULL))
                                                .bg(p.conflict)
                                                .font_family(mono_font.clone())
                                                .text_size(px(theme::FONT_SIZE_XS))
                                                .text_color(gpui::rgb(0xFFFFFF))
                                                .child(format!("!{count}")),
                                        )
                                    })
                                    .when(!has_conflicts && total_changes > 0, |btn| {
                                        let is_changes = active_view == ActiveView::Changes;
                                        btn.child(
                                            div()
                                                .px(px(6.0))
                                                .rounded(px(theme::RADIUS_FULL))
                                                .bg(if is_changes { p.accent_em } else { p.hover })
                                                .font_family(mono_font.clone())
                                                .text_size(px(theme::FONT_SIZE_XS))
                                                .text_color(if is_changes {
                                                    gpui::rgb(0xFFFFFF).into()
                                                } else {
                                                    p.muted
                                                })
                                                .child(total_changes.to_string()),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("header-view-history")
                                    .h(px(26.0))
                                    .px(px(12.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(theme::FONT_SIZE_SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .bg(if active_view == ActiveView::History {
                                        p.active
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if active_view == ActiveView::History {
                                        p.text
                                    } else {
                                        p.muted
                                    })
                                    .when(active_view != ActiveView::History, |btn| {
                                        btn.hover(move |s| s.text_color(p.text))
                                    })
                                    .tooltip(|w, cx| {
                                        Tooltip::new("提交图谱视图 (Ctrl+2)").build(w, cx)
                                    })
                                    .on_click(move |_ev, _window, cx| {
                                        state_history.update(cx, |s, cx| {
                                            s.set_active_view(ActiveView::History, cx);
                                        });
                                    })
                                    .child(icons::icon(semantic::GIT_GRAPH).size(px(14.0)))
                                    .child("提交图谱"),
                            ),
                    ),
            )
            .child(
                // 右侧区：抓取 / 拉取 / 推送 + 刷新 + 主题切换
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.0))
                    .flex_1()
                    .min_w_0()
                    .when(has_repo, |right| {
                        let fetch_loading = sync_action == Some(SyncAction::Fetch);
                        let pull_loading = sync_action == Some(SyncAction::Pull);
                        let push_loading = sync_action == Some(SyncAction::Push);

                        right.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    // 抓取
                                    div()
                                        .id("header-sync-fetch")
                                        .h(px(28.0))
                                        .px(px(8.0))
                                        .rounded(px(theme::RADIUS_MD))
                                        .border_1()
                                        .border_color(p.border)
                                        .bg(p.bg)
                                        .text_color(p.muted)
                                        .text_size(px(theme::FONT_SIZE_SM))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .when(busy, |b| b.opacity(0.5))
                                        .when(!busy, |b| {
                                            b.cursor_pointer()
                                                .hover(move |s| s.bg(p.hover).text_color(p.text))
                                                .on_click(move |_ev, _window, cx| {
                                                    state_fetch.update(cx, |s, cx| {
                                                        s.fetch_repo(None, cx);
                                                    });
                                                })
                                        })
                                        .tooltip(|w, cx| {
                                            Tooltip::new("抓取所有远程分支与标签更新 (git fetch)")
                                                .build(w, cx)
                                        })
                                        .child(if fetch_loading {
                                            Spinner::new()
                                                .icon(semantic::LOADER_SPIN)
                                                .color(p.accent)
                                                .with_size(px(14.0))
                                                .into_any_element()
                                        } else {
                                            icons::icon(semantic::FETCH)
                                                .size(px(14.0))
                                                .into_any_element()
                                        })
                                        .child("抓取"),
                                )
                                .child(
                                    // 拉取
                                    div()
                                        .id("header-sync-pull")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(theme::RADIUS_MD))
                                        .border_1()
                                        .border_color(if behind > 0 {
                                            modified_border
                                        } else {
                                            p.border
                                        })
                                        .bg(if behind > 0 { p.modified_bg } else { p.bg })
                                        .text_color(if behind > 0 { p.modified } else { p.muted })
                                        .text_size(px(theme::FONT_SIZE_SM))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(busy, |b| b.opacity(0.5))
                                        .when(!busy, |b| {
                                            b.cursor_pointer()
                                                .hover(move |s| {
                                                    if behind > 0 {
                                                        s.bg(pull_hover_bg)
                                                    } else {
                                                        s.bg(p.hover).text_color(p.text)
                                                    }
                                                })
                                                .on_click(move |_ev, _window, cx| {
                                                    state_pull.update(cx, |s, cx| {
                                                        s.pull_repo(None, None, cx);
                                                    });
                                                })
                                        })
                                        .tooltip(|w, cx| {
                                            Tooltip::new(
                                                "从远程仓库拉取更新（快进 git pull --ff-only）",
                                            )
                                            .build(w, cx)
                                        })
                                        .child(if pull_loading {
                                            Spinner::new()
                                                .icon(semantic::LOADER_SPIN)
                                                .color(if behind > 0 {
                                                    p.modified
                                                } else {
                                                    p.muted
                                                })
                                                .with_size(px(14.0))
                                                .into_any_element()
                                        } else {
                                            icons::icon(semantic::PULL)
                                                .size(px(14.0))
                                                .into_any_element()
                                        })
                                        .child("拉取")
                                        .when(behind > 0, |b| {
                                            b.child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(theme::FONT_SIZE_XS))
                                                    .child(format!("↓{behind}")),
                                            )
                                        }),
                                )
                                .child(
                                    // 推送
                                    div()
                                        .id("header-sync-push")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(theme::RADIUS_MD))
                                        .border_1()
                                        .border_color(if ahead > 0 {
                                            accent_em_border
                                        } else {
                                            p.border
                                        })
                                        .bg(if ahead > 0 { push_active_bg } else { p.bg })
                                        .text_color(if ahead > 0 { p.accent } else { p.muted })
                                        .text_size(px(theme::FONT_SIZE_SM))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(busy, |b| b.opacity(0.5))
                                        .when(!busy, |b| {
                                            b.cursor_pointer()
                                                .hover(move |s| {
                                                    if ahead > 0 {
                                                        s.bg(push_active_hover_bg)
                                                    } else {
                                                        s.bg(p.hover).text_color(p.text)
                                                    }
                                                })
                                                .on_click(move |_ev, _window, cx| {
                                                    state_push.update(cx, |s, cx| {
                                                        s.push_repo(None, None, false, cx);
                                                    });
                                                })
                                        })
                                        .tooltip(|w, cx| {
                                            Tooltip::new("推送本地提交至远程仓库 (git push)")
                                                .build(w, cx)
                                        })
                                        .child(if push_loading {
                                            Spinner::new()
                                                .icon(semantic::LOADER_SPIN)
                                                .color(if ahead > 0 { p.accent } else { p.muted })
                                                .with_size(px(14.0))
                                                .into_any_element()
                                        } else {
                                            icons::icon(semantic::PUSH)
                                                .size(px(14.0))
                                                .into_any_element()
                                        })
                                        .child("推送")
                                        .when(ahead > 0, |b| {
                                            b.child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(theme::FONT_SIZE_XS))
                                                    .child(format!("↑{ahead}")),
                                            )
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(16.0))
                            .mx(px(2.0))
                            .bg(p.border)
                            .flex_shrink_0(),
                    )
                    .when(has_repo, |right| {
                        right.child(
                            // 刷新按钮
                            div()
                                .id("header-refresh")
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(theme::RADIUS_MD))
                                .text_color(p.muted)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(busy, |b| b.opacity(0.5))
                                .when(!busy, |b| {
                                    b.cursor_pointer()
                                        .hover(move |s| s.bg(p.hover).text_color(p.text))
                                        .on_click(move |_ev, _window, cx| {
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
                                })
                                .tooltip(|w, cx| {
                                    Tooltip::new("刷新仓库状态与提交历史 (F5)").build(w, cx)
                                })
                                .child(if loading {
                                    Spinner::new()
                                        .icon(semantic::REFRESH)
                                        .color(p.muted)
                                        .with_size(px(14.0))
                                        .into_any_element()
                                } else {
                                    icons::icon(semantic::REFRESH)
                                        .size(px(14.0))
                                        .into_any_element()
                                }),
                        )
                    })
                    .child(
                        // 主题切换按钮（同步调用 theme::apply_theme）
                        div()
                            .id("header-toggle-theme")
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(theme::RADIUS_MD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.hover))
                            .tooltip(move |w, cx| {
                                Tooltip::new(if mode.is_dark() {
                                    "切换为浅色主题 (Light)"
                                } else {
                                    "切换为暗色主题 (VS Code Dark Modern)"
                                })
                                .build(w, cx)
                            })
                            .on_click(move |_ev, _window, cx| {
                                let next_mode = state_theme.update(cx, |s, cx| {
                                    s.toggle_theme(cx);
                                    s.theme
                                });
                                theme::apply_theme(next_mode, cx);
                            })
                            .child(
                                icons::icon(if mode.is_dark() {
                                    semantic::SUN
                                } else {
                                    semantic::MOON
                                })
                                .size(px(14.0))
                                .text_color(if mode.is_dark() {
                                    p.modified
                                } else {
                                    p.accent
                                }),
                            ),
                    ),
            )
    }
}
