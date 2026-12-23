//! 源代码管理顶部紧凑提交区视图（1:1 复刻 `src/components/CommitBox/CommitBox.tsx`）
//!
//! 功能：
//! - 冲突与仓库中间态（MERGE / REBASE / CHERRY_PICK / REVERT）警示横幅与中止操作二次确认
//! - 自适应高度多行提交说明输入框（`TextareaState::auto_grow`，约 60~156px）
//! - `Ctrl+Enter` / `Cmd+Enter` 快捷提交与首行 50/72 字符实时计数与边框警示
//! - 修改上次提交（Amend）复选框：勾选自动备份草稿并回填 HEAD 完整说明，取消恢复草稿
//! - 可折叠自定义作者姓名/邮箱抽屉（含「重置为仓库默认」与签名缺失提示）
//! - 主「提交」按钮 + 更多提交操作下拉菜单 + 次「一键推送」按钮（独立跟踪执行态）

use gpui::{
    App, Context, Entity, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, Size, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex,
};
use shunt_core::git::types::RepoState;

use crate::icons::{self, semantic};
use crate::state::{GitAppState, NoticeKind};
use crate::theme::{self, FONT_SIZE_BASE, FONT_SIZE_MICRO, FONT_SIZE_SM, FONT_SIZE_XS, RADIUS_MD, RADIUS_SM};

/// 仓库中间态中文标签
fn repo_state_label(repo_state: RepoState) -> &'static str {
    match repo_state {
        RepoState::Merge => "合并 (Merge)",
        RepoState::Rebase => "变基 (Rebase)",
        RepoState::CherryPick => "遴选 (Cherry-pick)",
        RepoState::Revert => "回滚 (Revert)",
        RepoState::Clean => "合并冲突",
    }
}

/// 首行摘要长度级别（50 软提示 / 72 硬提示）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SummaryLevel {
    Empty,
    Ok,
    Soft,
    Over,
}

fn classify_summary_len(len: usize) -> SummaryLevel {
    if len == 0 {
        SummaryLevel::Empty
    } else if len > 72 {
        SummaryLevel::Over
    } else if len > 50 {
        SummaryLevel::Soft
    } else {
        SummaryLevel::Ok
    }
}

/// 统计去重后的冲突文件数
fn count_conflicts(state: &GitAppState) -> usize {
    let Some(status) = state.status.as_ref() else {
        return 0;
    };
    let mut paths = std::collections::HashSet::new();
    for item in &status.conflicted {
        paths.insert(item.path.as_str());
    }
    for item in &status.unstaged {
        if item.status == shunt_core::FileDeltaStatus::Conflicted {
            paths.insert(item.path.as_str());
        }
    }
    paths.len()
}

/// 源代码管理顶部紧凑提交区视图
pub struct CommitBoxView {
    state: Entity<GitAppState>,
    message_input: Entity<TextareaState>,
    author_name_input: Entity<InputState>,
    author_email_input: Entity<InputState>,
    amend: bool,
    draft_before_amend: String,
    show_author_settings: bool,
    /// 本地标记普通提交请求正在等待收尾，用于仅在无报错时清空输入框
    pending_commit_reset: bool,
    /// 本地标记普通提交进行中（用于精确显示「提交中…」/「正在修改…」）
    committing: bool,
    /// 本地标记中止操作进行中
    aborting: bool,
    /// 本地标记一键提交并推送进行中（独立区分普通 SyncAction::Push）
    quick_running: bool,
    /// 本地内联轻提示（不主动 drain 全局 pending_notices，避免吞掉根壳 Toast）
    local_notice: Option<(NoticeKind, String)>,
    /// 上次观察到的仓库路径，用于在切换仓库时复位本地状态
    last_repo_path: Option<String>,
    /// 上次观察到的 author_name / author_email，用于防止双向订阅死循环
    last_synced_author_name: String,
    last_synced_author_email: String,
    _subscriptions: Vec<Subscription>,
}

impl CommitBoxView {
    /// 构造 `CommitBoxView` 并绑定全局状态与输入框事件订阅
    pub fn new(state: Entity<GitAppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (initial_repo, initial_name, initial_email) = {
            let s = state.read(cx);
            (
                s.repo_path.clone(),
                s.author_name.clone(),
                s.author_email.clone(),
            )
        };

        let message_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("提交说明（Ctrl+Enter 提交，首行建议 ≤ 50 字）")
        });

        let author_name_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("留空则使用仓库 user.name");
            if !initial_name.is_empty() {
                input.set_value(initial_name.clone(), window, cx);
            }
            input
        });

        let author_email_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("留空则使用仓库 user.email");
            if !initial_email.is_empty() {
                input.set_value(initial_email.clone(), window, cx);
            }
            input
        });

        let sub_state = cx.observe_in(&state, window, |this, state, window, cx| {
            this.on_state_changed(&state, window, cx);
        });

        let sub_msg = cx.subscribe_in(&message_input, window, |this, _input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    cx.notify();
                }
                InputEvent::PressEnter { secondary: true, .. } => {
                    this.trigger_commit(window, cx);
                }
                _ => {}
            }
        });

        let sub_name = cx.subscribe_in(&author_name_input, window, |this, input, event, _window, cx| {
            if matches!(event, InputEvent::Change) {
                let val = input.read(cx).value().to_string();
                if val != this.last_synced_author_name {
                    this.last_synced_author_name = val.clone();
                    this.state.update(cx, |s, cx| {
                        s.set_author_name(val, cx);
                    });
                }
            }
        });

        let sub_email = cx.subscribe_in(&author_email_input, window, |this, input, event, _window, cx| {
            if matches!(event, InputEvent::Change) {
                let val = input.read(cx).value().to_string();
                if val != this.last_synced_author_email {
                    this.last_synced_author_email = val.clone();
                    this.state.update(cx, |s, cx| {
                        s.set_author_email(val, cx);
                    });
                }
            }
        });

        Self {
            state,
            message_input,
            author_name_input,
            author_email_input,
            amend: false,
            draft_before_amend: String::new(),
            show_author_settings: false,
            pending_commit_reset: false,
            committing: false,
            aborting: false,
            quick_running: false,
            local_notice: None,
            last_repo_path: initial_repo,
            last_synced_author_name: initial_name,
            last_synced_author_email: initial_email,
            _subscriptions: vec![sub_state, sub_msg, sub_name, sub_email],
        }
    }

    /// 响应全局状态变化：切换仓库时复位本地状态、提交收尾清空草稿、同步签名输入框
    fn on_state_changed(
        &mut self,
        state: &Entity<GitAppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (repo_path, loading, has_error, is_blocked, author_name, author_email, amend) = {
            let s = state.read(cx);
            let conflicts = count_conflicts(s);
            let has_conflicts = s.status.as_ref().is_some_and(|st| st.has_conflicts) || conflicts > 0;
            let in_op = s
                .repo_info
                .as_ref()
                .is_some_and(|info| info.repo_state != RepoState::Clean);
            (
                s.repo_path.clone(),
                s.loading,
                s.error.is_some(),
                has_conflicts || in_op,
                s.author_name.clone(),
                s.author_email.clone(),
                self.amend,
            )
        };

        // 1. 切换仓库时重置本地状态，防止串库提交
        if repo_path != self.last_repo_path {
            self.last_repo_path = repo_path;
            self.amend = false;
            self.draft_before_amend.clear();
            self.pending_commit_reset = false;
            self.committing = false;
            self.aborting = false;
            self.quick_running = false;
            self.local_notice = None;
        }

        // 2. 反向同步签名输入框（仅当外部状态与本地缓存不一致，例如切换仓库或重置为默认）
        if author_name != self.last_synced_author_name {
            self.last_synced_author_name = author_name.clone();
            self.author_name_input.update(cx, |input, cx| {
                input.set_value(author_name, window, cx);
            });
        }
        if author_email != self.last_synced_author_email {
            self.last_synced_author_email = author_email.clone();
            self.author_email_input.update(cx, |input, cx| {
                input.set_value(author_email, window, cx);
            });
        }

        // 3. 普通提交完成后检查结果：仅在无错误时清空草稿与 Amend 开关
        if self.pending_commit_reset && !loading {
            self.pending_commit_reset = false;
            self.committing = false;
            if !has_error {
                self.message_input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                });
                self.local_notice = Some((
                    NoticeKind::Success,
                    if self.amend {
                        "已修改上次提交 (Amend)".to_string()
                    } else {
                        "提交已创建".to_string()
                    },
                ));
                self.amend = false;
                self.draft_before_amend.clear();
            }
        }

        if self.aborting && !loading {
            self.aborting = false;
        }

        // 4. 动态更新占位符与禁用状态
        let placeholder = if is_blocked {
            "请先解决所有冲突后再输入提交说明…"
        } else if amend && self.amend {
            "修改上次提交说明（Ctrl+Enter 确认 Amend）"
        } else {
            "提交说明（Ctrl+Enter 提交，首行建议 ≤ 50 字）"
        };
        self.message_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_disabled(is_blocked, cx);
        });

        cx.notify();
    }

    /// 计算当前提交/一键推送可用条件
    fn compute_availability(&self, cx: &App) -> (bool, bool, bool, bool) {
        let s = self.state.read(cx);
        let msg = self.message_input.read(cx).value();
        let conflicts = count_conflicts(s);
        let has_conflicts = s.status.as_ref().is_some_and(|st| st.has_conflicts) || conflicts > 0;
        let in_op = s
            .repo_info
            .as_ref()
            .is_some_and(|info| info.repo_state != RepoState::Clean);
        let is_blocked = has_conflicts || in_op;

        let has_head = s
            .repo_info
            .as_ref()
            .is_some_and(|info| !info.is_empty && (info.head_commit_sha.is_some() || !s.commits.is_empty()));
        let can_use_amend = s.repo_path.is_some() && has_head && !is_blocked;

        let staged_count = s.status.as_ref().map_or(0, |st| st.staged.len());
        let unstaged_count = s
            .status
            .as_ref()
            .map_or(0, |st| st.unstaged.len() + st.untracked.len());
        let has_any_changes = staged_count > 0 || unstaged_count > 0;

        let busy = self.committing || self.aborting || self.quick_running || s.loading || s.sync_loading;
        let msg_empty = msg.trim().is_empty();

        let can_commit = s.repo_path.is_some()
            && !is_blocked
            && !msg_empty
            && (self.amend || staged_count > 0)
            && !busy;
        let can_quick = s.repo_path.is_some()
            && !is_blocked
            && !self.amend
            && !msg_empty
            && has_any_changes
            && !busy;

        (can_commit, can_quick, can_use_amend, is_blocked)
    }

    /// 切换 Amend 开关，自动保存/恢复草稿并回填 HEAD 提交完整说明
    fn toggle_amend(&mut self, next_amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (_, _, can_use_amend, _) = self.compute_availability(cx);
        if next_amend && !can_use_amend {
            return;
        }
        if self.amend == next_amend {
            return;
        }

        self.amend = next_amend;
        if next_amend {
            let current_msg = self.message_input.read(cx).value().to_string();
            self.draft_before_amend = current_msg;

            let head_msg = {
                let s = self.state.read(cx);
                let matched = s.repo_info.as_ref().and_then(|info| {
                    info.head_commit_sha
                        .as_deref()
                        .and_then(|sha| s.commits.iter().find(|c| c.sha == sha))
                });
                let head = matched.or_else(|| s.commits.first());
                head.map(|c| {
                    let full = c.message.trim();
                    if full.is_empty() {
                        c.summary.trim().to_string()
                    } else {
                        full.to_string()
                    }
                })
                .filter(|m| !m.is_empty())
            };

            if let Some(msg) = head_msg {
                self.message_input.update(cx, |input, cx| {
                    input.set_value(msg, window, cx);
                });
            }
            self.message_input.update(cx, |input, cx| {
                input.set_placeholder("修改上次提交说明（Ctrl+Enter 确认 Amend）", window, cx);
                input.focus(window, cx);
            });
        } else {
            let restored = self.draft_before_amend.clone();
            self.message_input.update(cx, |input, cx| {
                input.set_value(restored, window, cx);
                input.set_placeholder("提交说明（Ctrl+Enter 提交，首行建议 ≤ 50 字）", window, cx);
            });
        }
        cx.notify();
    }

    /// 执行普通提交或 Amend 提交
    fn trigger_commit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (can_commit, _, _, _) = self.compute_availability(cx);
        if !can_commit {
            return;
        }
        let message = self.message_input.read(cx).value().to_string();
        let (author_name, author_email) = {
            let s = self.state.read(cx);
            (Some(s.author_name.clone()), Some(s.author_email.clone()))
        };
        let amend = self.amend;

        self.local_notice = None;
        self.committing = true;
        self.pending_commit_reset = true;
        self.state.update(cx, |s, cx| {
            s.create_commit(message, author_name, author_email, amend, cx);
        });
        cx.notify();
    }

    /// 执行一键全部暂存、提交并推送
    fn trigger_quick_commit_and_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, can_quick, _, _) = self.compute_availability(cx);
        if !can_quick {
            return;
        }
        let message = self.message_input.read(cx).value().to_string();
        let (author_name, author_email) = {
            let s = self.state.read(cx);
            (Some(s.author_name.clone()), Some(s.author_email.clone()))
        };

        self.local_notice = None;
        self.quick_running = true;
        let task = self.state.update(cx, |s, cx| {
            s.quick_commit_and_push(message, author_name, author_email, cx)
        });
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.quick_running = false;
                if result.committed {
                    view.message_input.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                    });
                    view.amend = false;
                    view.draft_before_amend.clear();
                    view.local_notice = Some(if result.pushed {
                        (NoticeKind::Success, "一键提交并推送成功".to_string())
                    } else {
                        (
                            NoticeKind::Info,
                            "提交已创建（未推送或推送失败，请查看提示）".to_string(),
                        )
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 打开中止操作二次确认弹窗
    fn open_abort_confirm(&mut self, op_label: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().clone();
        let title = format!("中止{op_label}操作？");
        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let entity = entity.clone();
            alert
                .title(title.clone())
                .description(
                    "确定要中止当前进行中的操作并还原工作区吗？所有尚未提交的合并解决进度将被撤销。\n\n警告：中止操作将清除当前冲突解决状态并重置暂存区到操作开始前的状态，未另行保存的手工修改可能会丢失。",
                )
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .cancel_text("取消")
                        .ok_text("确认中止操作")
                        .ok_variant(gpui_component::button::ButtonVariant::Danger),
                )
                .on_ok(move |_ev, _window, cx| {
                    entity.update(cx, |this, cx| {
                        this.aborting = true;
                        this.state.update(cx, |s, cx| {
                            s.abort_operation(cx);
                        });
                        cx.notify();
                    });
                    true
                })
        });
    }
}

impl Render for CommitBoxView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            mode,
            repo_path_exists,
            current_branch,
            repo_state,
            conflict_count,
            has_conflicts,
            staged_count,
            author_name,
            author_email,
            identity_touched,
            sig_missing,
            busy,
        ) = {
            let s = self.state.read(cx);
            let conflicts = count_conflicts(s);
            let hc = s.status.as_ref().is_some_and(|st| st.has_conflicts) || conflicts > 0;
            let rs = s.repo_info.as_ref().map_or(RepoState::Clean, |r| r.repo_state);
            let sc = s.status.as_ref().map_or(0, |st| st.staged.len());
            let missing = s.repo_path.is_some()
                && s.author_name.trim().is_empty()
                && s.author_email.trim().is_empty()
                && s.signature
                    .as_ref()
                    .is_some_and(|sig| {
                        sig.name.as_deref().unwrap_or("").trim().is_empty()
                            || sig.email.as_deref().unwrap_or("").trim().is_empty()
                    });
            let is_busy = self.committing || self.aborting || self.quick_running || s.loading || s.sync_loading;
            (
                s.theme,
                s.repo_path.is_some(),
                s.current_branch.clone(),
                rs,
                conflicts,
                hc,
                sc,
                s.author_name.clone(),
                s.author_email.clone(),
                s.identity_touched,
                missing,
                is_busy,
            )
        };

        let p = theme::palette(mode);
        let is_in_op = repo_state != RepoState::Clean;
        let is_blocked = has_conflicts || is_in_op;
        let op_label = repo_state_label(repo_state);

        let message_text = self.message_input.read(cx).value();
        let first_line = message_text.split('\n').next().unwrap_or("");
        let summary_len = first_line.chars().count();
        let summary_level = classify_summary_len(summary_len);

        let (can_commit, can_quick, can_use_amend, _) = self.compute_availability(cx);

        let identity_label = if !author_name.trim().is_empty() {
            author_name.trim().to_string()
        } else if !author_email.trim().is_empty() {
            author_email.trim().to_string()
        } else {
            "Git 默认署名".to_string()
        };

        let identity_tooltip = if !author_name.is_empty() || !author_email.is_empty() {
            format!(
                "当前提交署名：{} <{}>{}",
                if author_name.is_empty() { "(未填姓名)" } else { &author_name },
                if author_email.is_empty() { "(未填邮箱)" } else { &author_email },
                if identity_touched { "（已自定义覆盖）" } else { "（来自仓库 Git 配置）" }
            )
        } else if sig_missing {
            "未检测到仓库 user.name / user.email 配置，点击展开填写".to_string()
        } else {
            "当前将使用 Git 默认配置身份，点击展开临时覆盖".to_string()
        };

        let textarea_border_color = if is_blocked {
            p.conflict.opacity(0.45)
        } else {
            match summary_level {
                SummaryLevel::Over => p.deleted,
                SummaryLevel::Soft => p.modified.opacity(0.75),
                SummaryLevel::Empty | SummaryLevel::Ok => p.border,
            }
        };

        let counter_color = match summary_level {
            SummaryLevel::Over => p.deleted,
            SummaryLevel::Soft => p.modified,
            SummaryLevel::Empty | SummaryLevel::Ok => p.faint,
        };
        let counter_limit = if summary_len > 50 { 72 } else { 50 };

        let commit_btn_text = if self.committing {
            if self.amend {
                "正在修改…".to_string()
            } else {
                "提交中…".to_string()
            }
        } else if self.amend {
            if staged_count > 0 {
                format!("Amend 提交 ({staged_count})")
            } else {
                "Amend 提交".to_string()
            }
        } else if staged_count > 0 {
            format!("提交 ({staged_count})")
        } else {
            "提交".to_string()
        };

        let entity_for_menu = cx.entity().clone();
        let amend_active = self.amend;

        v_flex()
            .w_full()
            .flex_shrink_0()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .px(px(12.0))
            .py(px(10.0))
            .gap(px(8.0))
            // 1. 头部：标题、分支徽章与可折叠署名抽屉入口
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(FONT_SIZE_XS))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.muted)
                                    .flex_shrink_0()
                                    .child("提交"),
                            )
                            .when_some(current_branch, |el, branch| {
                                el.child(
                                    h_flex()
                                        .gap(px(4.0))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(p.elevated)
                                        .border_1()
                                        .border_color(p.border_muted)
                                        .max_w(px(130.0))
                                        .min_w_0()
                                        .child(
                                            icons::icon(semantic::GIT_BRANCH)
                                                .size(px(11.0))
                                                .text_color(p.accent)
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(FONT_SIZE_XS))
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_color(p.text.opacity(0.9))
                                                .truncate()
                                                .child(branch),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("commit-author-toggle")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(RADIUS_SM))
                            .max_w(px(165.0))
                            .min_w_0()
                            .cursor_pointer()
                            .bg(if self.show_author_settings { p.active } else { gpui::transparent_black() })
                            .hover(|s| s.bg(p.hover))
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(if self.show_author_settings { p.text } else { p.muted })
                            .tooltip(move |window, cx| Tooltip::new(identity_tooltip.clone()).build(window, cx))
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.show_author_settings = !this.show_author_settings;
                                cx.notify();
                            }))
                            .child(
                                icons::icon(if sig_missing { semantic::ALERT_TRIANGLE } else { semantic::USER })
                                    .size(px(12.0))
                                    .text_color(if sig_missing { p.modified } else { p.muted })
                                    .flex_shrink_0(),
                            )
                            .child(div().truncate().child(identity_label))
                            .when(identity_touched, |el| {
                                el.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded_full()
                                        .bg(p.accent)
                                        .flex_shrink_0(),
                                )
                            })
                            .child(
                                icons::icon(if self.show_author_settings {
                                    semantic::CHEVRON_UP
                                } else {
                                    semantic::CHEVRON_DOWN
                                })
                                .size(px(12.0))
                                .text_color(p.faint)
                                .flex_shrink_0(),
                            ),
                    ),
            )
            // 2. 冲突 / 仓库中间态警示横幅
            .when(is_blocked, |el| {
                let heading = if has_conflicts {
                    format!("存在 {} 处未解决冲突", conflict_count.max(1))
                } else {
                    format!("仓库处于{op_label}中间态")
                };
                el.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(RADIUS_MD))
                        .bg(p.conflict_bg)
                        .border_1()
                        .border_color(p.conflict.opacity(0.4))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .gap(px(6.0))
                                .child(
                                    icons::icon(semantic::ALERT_TRIANGLE)
                                        .size(px(14.0))
                                        .text_color(p.conflict)
                                        .mt(px(1.0))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(FONT_SIZE_SM))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(p.conflict)
                                                .child(heading),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(p.text.opacity(0.85))
                                                .child("请先在下方「合并冲突」分组中解决所有冲突后再提交，或中止当前操作。"),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("commit-abort-operation")
                                .danger()
                                .xsmall()
                                .disabled(busy)
                                .loading(self.aborting)
                                .icon(icons::icon(semantic::BAN).size(px(12.0)))
                                .label("中止操作")
                                .tooltip("中止当前合并/变基/遴选/回滚操作并还原工作区")
                                .on_click(cx.listener(move |this, _ev, window, cx| {
                                    this.open_abort_confirm(op_label, window, cx);
                                })),
                        ),
                )
            })
            // 3. 可折叠「提交署名」配置抽屉
            .when(self.show_author_settings, |el| {
                el.child(
                    v_flex()
                        .w_full()
                        .gap(px(6.0))
                        .p(px(8.0))
                        .rounded(px(RADIUS_MD))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(FONT_SIZE_SM))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(p.text)
                                                .child("提交署名"),
                                        )
                                        .child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(RADIUS_SM))
                                                .bg(if identity_touched { p.select } else { p.elevated })
                                                .text_size(px(FONT_SIZE_MICRO))
                                                .text_color(if identity_touched { p.accent } else { p.faint })
                                                .child(if identity_touched { "已自定义" } else { "仓库默认" }),
                                        ),
                                )
                                .child(
                                    Button::new("commit-reset-author")
                                        .ghost()
                                        .xsmall()
                                        .disabled(!repo_path_exists)
                                        .icon(icons::icon(semantic::ROTATE_CCW).size(px(12.0)))
                                        .label("重置为仓库默认")
                                        .tooltip("重新读取当前仓库 Git 配置中的 user.name 与 user.email")
                                        .on_click(cx.listener(|this, _ev, _window, cx| {
                                            this.state.update(cx, |s, cx| {
                                                s.reset_author_identity(cx);
                                            });
                                        })),
                                ),
                        )
                        .when(sig_missing, |inner| {
                            inner.child(
                                h_flex()
                                    .gap(px(5.0))
                                    .px(px(6.0))
                                    .py(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(p.modified_bg)
                                    .border_1()
                                    .border_color(p.modified.opacity(0.35))
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(p.modified)
                                    .child(
                                        icons::icon(semantic::ALERT_TRIANGLE)
                                            .size(px(12.0))
                                            .flex_shrink_0(),
                                    )
                                    .child("未检测到完整的 Git user.name / user.email 配置，请在下方填写后提交"),
                            )
                        })
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w(px(32.0))
                                        .text_size(px(FONT_SIZE_XS))
                                        .text_color(p.faint)
                                        .flex_shrink_0()
                                        .child("姓名"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&self.author_name_input).small()),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w(px(32.0))
                                        .text_size(px(FONT_SIZE_XS))
                                        .text_color(p.faint)
                                        .flex_shrink_0()
                                        .child("邮箱"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&self.author_email_input).small()),
                                ),
                        ),
                )
            })
            // 4. 自适应多行提交说明输入框 + Amend 开关 + 50/72 字符计数器
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .min_h(px(60.0))
                            .max_h(px(156.0))
                            .rounded(px(RADIUS_MD))
                            .bg(p.bg)
                            .border_1()
                            .border_color(textarea_border_color)
                            .px(px(6.0))
                            .py(px(4.0))
                            .when(is_blocked, |el| el.opacity(0.65))
                            .child(
                                Textarea::new(&self.message_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .disabled(is_blocked)
                                    .w_full()
                                    .text_size(px(FONT_SIZE_BASE))
                                    .text_color(p.text),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(2.0))
                            .child(
                                Checkbox::new("commit-amend-checkbox")
                                    .xsmall()
                                    .checked(self.amend)
                                    .disabled(!can_use_amend || busy)
                                    .label("修改上次提交")
                                    .tooltip(if can_use_amend {
                                        "勾选后自动预填最新 HEAD 提交信息，并直接改写上次提交（git commit --amend）"
                                    } else {
                                        "当前仓库暂无历史提交或存在冲突，无法启用 Amend"
                                    })
                                    .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                        this.toggle_amend(*checked, window, cx);
                                    })),
                            )
                            .child(
                                h_flex()
                                    .gap(px(4.0))
                                    .flex_shrink_0()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(counter_color)
                                    .when(summary_level == SummaryLevel::Over, |el| {
                                        el.font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child("超 72 字")
                                    })
                                    .when(summary_level == SummaryLevel::Soft, |el| {
                                        el.font_weight(gpui::FontWeight::MEDIUM)
                                            .child("建议 ≤50")
                                    })
                                    .child(format!("{summary_len}/{counter_limit}")),
                            ),
                    ),
            )
            // 5. 本地轻提示横幅（不吞掉全局 pending_notices）
            .when_some(self.local_notice.clone(), |el, (kind, msg)| {
                let (bg, fg, border_c) = match kind {
                    NoticeKind::Success => (p.added_bg, p.added, p.added.opacity(0.30)),
                    NoticeKind::Warning => (p.modified_bg, p.modified, p.modified.opacity(0.30)),
                    NoticeKind::Error => (p.deleted_bg, p.deleted, p.deleted.opacity(0.30)),
                    NoticeKind::Info => (p.select, p.accent, p.accent.opacity(0.30)),
                };
                el.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .gap(px(6.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(RADIUS_MD))
                        .bg(bg)
                        .border_1()
                        .border_color(border_c)
                        .text_size(px(FONT_SIZE_SM))
                        .text_color(fg)
                        .child(div().flex_1().min_w_0().truncate().child(msg))
                        .child(
                            div()
                                .id("commit-notice-close")
                                .p(px(2.0))
                                .rounded(px(RADIUS_SM))
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover))
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.local_notice = None;
                                    cx.notify();
                                }))
                                .child(icons::icon(semantic::CLOSE).size(px(12.0))),
                        ),
                )
            })
            // 6. 底部紧凑操作栏：主提交组合按钮 + 一键推送按钮
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6.0))
                    // 组合提交按钮：主提交 + 下拉菜单
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .id("commit-submit-btn")
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(32.0))
                                    .px(px(10.0))
                                    .rounded_tl(px(RADIUS_MD))
                                    .rounded_bl(px(RADIUS_MD))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .text_size(px(FONT_SIZE_BASE))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .when(can_commit, |el| {
                                        el.bg(p.primary)
                                            .text_color(gpui::rgb(0xFFFFFF))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.primary_hover))
                                            .active(|s| s.bg(p.primary_active))
                                            .on_click(cx.listener(|this, _ev, window, cx| {
                                                this.trigger_commit(window, cx);
                                            }))
                                    })
                                    .when(!can_commit, |el| {
                                        el.bg(p.elevated)
                                            .text_color(p.faint)
                                            .border_1()
                                            .border_color(p.border)
                                    })
                                    .child(if self.committing {
                                        Spinner::new().with_size(Size::XSmall).into_any_element()
                                    } else {
                                        icons::icon(semantic::GIT_COMMIT)
                                            .size(px(14.0))
                                            .flex_shrink_0()
                                            .into_any_element()
                                    })
                                    .child(div().truncate().child(commit_btn_text)),
                            )
                            .child(
                                Button::new("commit-actions-dropdown-btn")
                                    .ghost()
                                    .w(px(28.0))
                                    .h(px(32.0))
                                    .disabled(busy || is_blocked)
                                    .rounded(px(RADIUS_SM))
                                    .bg(if can_commit { p.primary } else { p.elevated })
                                    .text_color(if can_commit {
                                        gpui::rgb(0xFFFFFF).into()
                                    } else {
                                        p.muted
                                    })
                                    .icon(icons::icon(semantic::CHEVRON_DOWN).size(px(13.0)))
                                    .tooltip("更多提交操作")
                                    .dropdown_menu(move |menu: PopupMenu, _window, _cx| {
                                        let e1 = entity_for_menu.clone();
                                        let e2 = entity_for_menu.clone();
                                        let e3 = entity_for_menu.clone();
                                        menu.min_w(px(210.0))
                                            .item(
                                                PopupMenuItem::new(if amend_active {
                                                    "修改上次提交 (Amend)"
                                                } else {
                                                    "提交已暂存更改"
                                                })
                                                .icon(semantic::GIT_COMMIT)
                                                .disabled(!can_commit)
                                                .on_click(move |_ev, window, cx| {
                                                    e1.update(cx, |this, cx| {
                                                        this.trigger_commit(window, cx);
                                                    });
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new("一键暂存、提交并推送")
                                                    .icon(semantic::ROCKET)
                                                    .disabled(!can_quick)
                                                    .on_click(move |_ev, window, cx| {
                                                        e2.update(cx, |this, cx| {
                                                            this.trigger_quick_commit_and_push(window, cx);
                                                        });
                                                    }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new("切换修改上次提交 (Amend)")
                                                    .icon(semantic::HISTORY)
                                                    .checked(amend_active)
                                                    .disabled(!can_use_amend || is_blocked)
                                                    .on_click(move |_ev, window, cx| {
                                                        e3.update(cx, |this, cx| {
                                                            this.toggle_amend(!amend_active, window, cx);
                                                        });
                                                    }),
                                            )
                                    }),
                            ),
                    )
                    // 一键提交并推送按钮
                    .child(
                        div()
                            .id("commit-quick-push-btn")
                            .h(px(32.0))
                            .px(px(10.0))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .text_size(px(FONT_SIZE_SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(can_quick, |el| {
                                el.bg(p.accent_em)
                                    .text_color(gpui::rgb(0xFFFFFF))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.accent_em.opacity(0.90)))
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.trigger_quick_commit_and_push(window, cx);
                                    }))
                            })
                            .when(self.quick_running, |el| {
                                el.bg(p.accent_em).text_color(gpui::rgb(0xFFFFFF))
                            })
                            .when(!can_quick && !self.quick_running, |el| {
                                el.bg(p.elevated)
                                    .text_color(p.faint)
                                    .border_1()
                                    .border_color(p.border)
                            })
                            .child(if self.quick_running {
                                Spinner::new().with_size(Size::XSmall).into_any_element()
                            } else {
                                icons::icon(semantic::ROCKET)
                                    .size(px(13.0))
                                    .flex_shrink_0()
                                    .into_any_element()
                            })
                            .child(if self.quick_running { "推送中…" } else { "一键推送" }),
                    ),
            )
    }
}
