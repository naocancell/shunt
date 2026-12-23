//! 24px 底部状态栏视图 (StatusBarView)
//!
//! 左侧：实时监听/加载状态圆点+文案、当前分支按钮（跳 History）、HEAD 短 SHA 复制按钮（1500ms Check 反馈+Notice）、
//!       仓库中间态徽章（枚举原文 `MERGE` / `REBASE` / `CHERRY_PICK` / `REVERT`）
//! 右侧：冲突/变动统计按钮（跳 Changes）、快捷键提示、`UTF-8`、`Shunt v0.1.0`

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, div, ease_in_out, prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme, tooltip::Tooltip};
use shunt_core::RepoState;

use crate::icons::{self, semantic};
use crate::state::{ActiveView, GitAppState, NoticeKind};
use crate::theme;
use crate::views::header::{compute_status_counts, current_branch_tracking};

/// 复制反馈持续时长（毫秒）
const COPY_FEEDBACK_MS: u64 = 1500;

/// 仓库中间态枚举原文（规格书 2.2）
fn repo_state_raw_label(state: RepoState) -> Option<&'static str> {
    match state {
        RepoState::Clean => None,
        RepoState::Merge => Some("MERGE"),
        RepoState::Rebase => Some("REBASE"),
        RepoState::CherryPick => Some("CHERRY_PICK"),
        RepoState::Revert => Some("REVERT"),
    }
}

/// 截取前 7 位短 SHA
fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// 底部状态栏视图
pub struct StatusBarView {
    state: Entity<GitAppState>,
    copied_head: bool,
    _copy_reset_task: Option<Task<()>>,
    _state_sub: Subscription,
}

impl StatusBarView {
    /// 创建 `StatusBarView` 视图实体
    pub fn new(state: Entity<GitAppState>, cx: &mut Context<Self>) -> Self {
        let state_sub = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });
        Self {
            state,
            copied_head: false,
            _copy_reset_task: None,
            _state_sub: state_sub,
        }
    }

    /// 复制 HEAD 完整 SHA，触发 info 通知并显示 1500ms 绿色 Check 图标
    fn copy_head_sha(&mut self, sha: String, cx: &mut Context<Self>) {
        let short = short_sha(&sha);
        cx.write_to_clipboard(ClipboardItem::new_string(sha));
        self.state.update(cx, |s, cx| {
            s.show_notice(NoticeKind::Info, format!("已复制 HEAD SHA：{short}"), cx);
        });
        self.copied_head = true;
        cx.notify();

        self._copy_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(COPY_FEEDBACK_MS))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.copied_head = false;
                view._copy_reset_task = None;
                cx.notify();
            });
        }));
    }
}

impl Render for StatusBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            mode,
            repo_info,
            current_branch,
            ahead,
            behind,
            conflict_count,
            total_changes,
            has_conflicts,
            loading,
            sync_loading,
            watcher_active,
        ) = {
            let s = self.state.read(cx);
            let (_upstream, ahead, behind) = current_branch_tracking(s);
            let (conflicts, total, has_conflicts) = compute_status_counts(s.status.as_ref());
            (
                s.theme,
                s.repo_info.clone(),
                s.current_branch.clone(),
                ahead,
                behind,
                conflicts,
                total,
                has_conflicts,
                s.loading,
                s.sync_loading,
                s.watcher_active,
            )
        };

        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();
        let is_busy = loading || sync_loading;
        let copied_head = self.copied_head;

        let status_dot_color = if is_busy {
            p.modified
        } else {
            p.added
        };
        let status_tooltip = if is_busy {
            "正在同步或加载仓库状态…"
        } else if watcher_active {
            "原生桌面宿主 · 已启用后端文件系统自动监听"
        } else {
            "原生桌面宿主 · 实时监听待仓库打开后启动"
        };

        let state_to_history = self.state.clone();
        let state_to_changes = self.state.clone();

        div()
            .id("app-status-bar")
            .w_full()
            .h(px(theme::STATUS_BAR_HEIGHT))
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .flex_shrink_0()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.border)
            .text_size(px(theme::FONT_SIZE_XS))
            .text_color(p.muted)
            .child(
                // 左侧组：监听状态 + 当前分支 + HEAD 短 SHA + 仓库中间态徽章
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .min_w_0()
                    .child(
                        div()
                            .id("status-bar-watcher")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .tooltip(move |w, cx| Tooltip::new(status_tooltip).build(w, cx))
                            .child(if is_busy {
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(theme::RADIUS_FULL))
                                    .bg(status_dot_color)
                                    .with_animation(
                                        "status-bar-busy-pulse",
                                        Animation::new(Duration::from_millis(1200))
                                            .repeat()
                                            .with_easing(ease_in_out),
                                        |dot, delta| {
                                            let wave = 1.0 - (delta * 2.0 - 1.0).abs();
                                            dot.opacity(0.35 + 0.65 * wave)
                                        },
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(theme::RADIUS_FULL))
                                    .bg(status_dot_color)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        icons::icon(semantic::RADIO)
                                            .size(px(12.0))
                                            .text_color(if is_busy { p.modified } else { p.added }),
                                    )
                                    .child("实时监听"),
                            ),
                    )
                    .when_some(repo_info, |left, info| {
                        let branch_text = if info.is_detached {
                            "HEAD (游离)".to_string()
                        } else {
                            current_branch.clone().unwrap_or_else(|| "HEAD".to_string())
                        };
                        let head_sha = info.head_commit_sha.clone();
                        let state_badge = repo_state_raw_label(info.repo_state);

                        left.child(
                            div()
                                .id("status-bar-branch")
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .max_w(px(180.0))
                                .min_w_0()
                                .cursor_pointer()
                                .font_family(mono_font.clone())
                                .hover(move |s| s.text_color(p.text))
                                .tooltip(|w, cx| {
                                    Tooltip::new("点击前往提交图谱视图").build(w, cx)
                                })
                                .on_click(move |_ev, _window, cx| {
                                    state_to_history.update(cx, |s, cx| {
                                        s.set_active_view(ActiveView::History, cx);
                                    });
                                })
                                .child(
                                    icons::icon(semantic::GIT_BRANCH)
                                        .size(px(12.0))
                                        .text_color(p.accent)
                                        .flex_shrink_0(),
                                )
                                .child(div().min_w_0().truncate().child(branch_text))
                                .when(ahead > 0 || behind > 0, |btn| {
                                    let mut text = String::new();
                                    if ahead > 0 {
                                        text.push_str(&format!("↑{ahead}"));
                                    }
                                    if behind > 0 {
                                        text.push_str(&format!("↓{behind}"));
                                    }
                                    btn.child(
                                        div()
                                            .flex_shrink_0()
                                            .ml(px(2.0))
                                            .text_size(px(theme::FONT_SIZE_MICRO))
                                            .text_color(p.faint)
                                            .child(text),
                                    )
                                }),
                        )
                        .when_some(head_sha, |row, sha| {
                            let short = short_sha(&sha);
                            let tip = format!("点击复制完整 HEAD SHA：{sha}");
                            let sha_for_click = sha.clone();
                            row.child(
                                div()
                                    .id("status-bar-head-sha")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .font_family(mono_font.clone())
                                    .hover(move |s| s.text_color(p.text))
                                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                                        this.copy_head_sha(sha_for_click.clone(), cx);
                                    }))
                                    .when(copied_head, |btn| {
                                        btn.child(
                                            icons::icon(semantic::CHECK)
                                                .size(px(12.0))
                                                .text_color(p.added),
                                        )
                                    })
                                    .child(format!("HEAD {short}")),
                            )
                        })
                        .when_some(state_badge, |row, badge| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .bg(p.conflict_bg)
                                    .font_family(mono_font.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.conflict)
                                    .child(badge),
                            )
                        })
                    }),
            )
            .child(
                // 右侧组：冲突/变动统计 + 快捷键提示 + 编码 + 版本
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .flex_shrink_0()
                    .when(self.state.read(cx).repo_info.is_some(), |right| {
                        right.child(
                            div()
                                .id("status-bar-changes")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .font_family(mono_font.clone())
                                .hover(move |s| s.text_color(p.text))
                                .tooltip(|w, cx| {
                                    Tooltip::new("点击前往源代码管理视图").build(w, cx)
                                })
                                .on_click(move |_ev, _window, cx| {
                                    state_to_changes.update(cx, |s, cx| {
                                        s.set_active_view(ActiveView::Changes, cx);
                                    });
                                })
                                .when(has_conflicts, |btn| {
                                    btn.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.conflict)
                                            .child(
                                                icons::icon(semantic::ALERT_TRIANGLE)
                                                    .size(px(12.0)),
                                            )
                                            .child(format!("{conflict_count} 冲突")),
                                    )
                                })
                                .child(format!("{total_changes} 变动")),
                        )
                    })
                    .child(
                        div()
                            .text_color(p.faint)
                            .child("Ctrl+B 侧栏 · Ctrl+1/2 视图"),
                    )
                    .child(div().font_family(mono_font.clone()).child("UTF-8"))
                    .child(
                        div()
                            .font_family(mono_font)
                            .text_color(p.faint)
                            .child(concat!("Shunt v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }
}
