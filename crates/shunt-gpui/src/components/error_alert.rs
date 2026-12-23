//! 全局错误通知条组件 (ErrorAlert)
//!
//! 位于 Header 下方、主工作区上方，展示标准 `GitError`：
//! - 错误码药丸（严格对齐 `SCREAMING_SNAKE_CASE` 契约）
//! - 中文错误消息摘要
//! - 可展开/收起的底层 `details` 详情区
//! - 一键复制完整错误信息（1500ms 绿色 Check 反馈）
//! - 关闭 `×` 按钮（同时重置详情展开状态并调用 `clear_error`）

use std::time::Duration;

use gpui::{
    App, ClipboardItem, Context, Entity, Global, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme, Sizable, Size, scroll::ScrollableElement, tooltip::Tooltip};
use shunt_core::git::error::{GitError, GitErrorCode};

use crate::icons::{self, semantic};
use crate::state::GitAppState;
use crate::theme;

/// 复制按钮反馈持续时间（毫秒）
const COPY_FEEDBACK_MS: u64 = 1500;

/// 挂载于 `App` 全局的错误条瞬态 UI 状态（避免污染 `GitAppState` 或改变函数签名）
#[derive(Default)]
struct ErrorAlertUiState {
    expanded_for_key: Option<String>,
    copied_for_key: Option<String>,
    copy_seq: u64,
}

impl Global for ErrorAlertUiState {}

/// 将 `GitErrorCode` 格式化为前后端冻结契约中的 `SCREAMING_SNAKE_CASE` 字符串
pub fn format_error_code(code: GitErrorCode) -> &'static str {
    match code {
        GitErrorCode::RepoNotFound => "REPO_NOT_FOUND",
        GitErrorCode::InvalidGitRepo => "INVALID_GIT_REPO",
        GitErrorCode::InvalidPath => "INVALID_PATH",
        GitErrorCode::IndexLocked => "INDEX_LOCKED",
        GitErrorCode::EmptyIndex => "EMPTY_INDEX",
        GitErrorCode::EmptyCommitMessage => "EMPTY_COMMIT_MESSAGE",
        GitErrorCode::FileNotFound => "FILE_NOT_FOUND",
        GitErrorCode::FileLocked => "FILE_LOCKED",
        GitErrorCode::CommitNotFound => "COMMIT_NOT_FOUND",
        GitErrorCode::BranchNotFound => "BRANCH_NOT_FOUND",
        GitErrorCode::BranchNotMerged => "BRANCH_NOT_MERGED",
        GitErrorCode::MergeConflict => "MERGE_CONFLICT",
        GitErrorCode::TagExists => "TAG_EXISTS",
        GitErrorCode::DirtyWorktree => "DIRTY_WORKTREE",
        GitErrorCode::OperationInProgress => "OPERATION_IN_PROGRESS",
        GitErrorCode::Git2Error => "GIT2_ERROR",
        GitErrorCode::IoError => "IO_ERROR",
        GitErrorCode::Timeout => "TIMEOUT",
        GitErrorCode::Unknown => "UNKNOWN",
    }
}

/// 生成当前错误的稳定指纹键，用于在新错误到来时自动收起旧的详情面板
fn error_fingerprint(error: &GitError) -> String {
    let code = format_error_code(error.code);
    match &error.details {
        Some(details) => format!("{code}|{}|{details}", error.message),
        None => format!("{code}|{}", error.message),
    }
}

/// 组装复制到剪贴板的完整错误文本（与原前端 `[CODE] message\ndetails` 保持一致）
fn format_copy_payload(error: &GitError) -> String {
    let code = format_error_code(error.code);
    match &error.details {
        Some(details) if !details.is_empty() => format!("[{code}] {}\n{details}", error.message),
        _ => format!("[{code}] {}", error.message),
    }
}

/// 当 `GitAppState::error` 为 `Some` 时渲染全局错误横幅
pub fn render_error_alert(
    state: &Entity<GitAppState>,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let (error, mode) = {
        let s = state.read(cx);
        (s.error.clone()?, s.theme)
    };

    let p = theme::palette(mode);
    let mono_font = cx.theme().mono_font_family.clone();
    let code_text = format_error_code(error.code);
    let key = error_fingerprint(&error);
    let payload = format_copy_payload(&error);
    let details = error.details.clone().filter(|d| !d.trim().is_empty());
    let has_details = details.is_some();

    let ui = cx.try_global::<ErrorAlertUiState>();
    let expanded = ui
        .and_then(|u| u.expanded_for_key.as_deref())
        .is_some_and(|k| k == key);
    let copied = ui
        .and_then(|u| u.copied_for_key.as_deref())
        .is_some_and(|k| k == key);

    let key_for_toggle = key.clone();
    let key_for_copy = key.clone();
    let state_for_close = state.clone();

    let mut deleted_pill_bg = p.deleted;
    deleted_pill_bg.a = 0.15;
    let mut deleted_border = p.deleted;
    deleted_border.a = 0.35;
    let mut details_bg = p.bg;
    details_bg.a = 0.85;

    Some(
        div()
            .id("global-error-alert")
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .bg(p.deleted_bg)
            .border_b_1()
            .border_color(deleted_border)
            .px(px(14.0))
            .py(px(8.0))
            .text_size(px(theme::FONT_SIZE_BASE))
            .text_color(p.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(
                        // 左侧：错误图标 + 错误码药丸 + 消息摘要 + 详情折叠开关
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                icons::icon(semantic::ALERT_CIRCLE)
                                    .with_size(Size::Small)
                                    .text_color(p.deleted)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .bg(deleted_pill_bg)
                                    .font_family(mono_font.clone())
                                    .text_size(px(theme::FONT_SIZE_XS))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.deleted)
                                    .child(code_text),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(error.message.clone()),
                            )
                            .when(has_details, |this| {
                                this.child(
                                    div()
                                        .id("error-alert-details-toggle")
                                        .flex()
                                        .items_center()
                                        .gap(px(2.0))
                                        .flex_shrink_0()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(theme::RADIUS_SM))
                                        .cursor_pointer()
                                        .text_size(px(theme::FONT_SIZE_SM))
                                        .text_color(p.muted)
                                        .hover(|s| s.bg(p.hover).text_color(p.text))
                                        .tooltip(|w, cx| {
                                            Tooltip::new("展开或收起底层错误详情").build(w, cx)
                                        })
                                        .on_click(move |_ev, _window, cx| {
                                            let next = !cx
                                                .try_global::<ErrorAlertUiState>()
                                                .and_then(|u| u.expanded_for_key.as_deref())
                                                .is_some_and(|k| k == key_for_toggle);
                                            let mut ui = cx
                                                .try_global::<ErrorAlertUiState>()
                                                .map(|u| ErrorAlertUiState {
                                                    expanded_for_key: u.expanded_for_key.clone(),
                                                    copied_for_key: u.copied_for_key.clone(),
                                                    copy_seq: u.copy_seq,
                                                })
                                                .unwrap_or_default();
                                            ui.expanded_for_key =
                                                next.then(|| key_for_toggle.clone());
                                            cx.set_global(ui);
                                            cx.refresh_windows();
                                        })
                                        .child(
                                            icons::icon(if expanded {
                                                semantic::CHEVRON_DOWN
                                            } else {
                                                semantic::CHEVRON_RIGHT
                                            })
                                            .size(px(14.0)),
                                        )
                                        .child("详情"),
                                )
                            }),
                    )
                    .child(
                        // 右侧：复制与关闭按钮
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("error-alert-copy")
                                    .p(px(4.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .cursor_pointer()
                                    .text_color(if copied { p.added } else { p.muted })
                                    .hover(|s| s.bg(deleted_pill_bg).text_color(p.text))
                                    .tooltip(|w, cx| Tooltip::new("复制错误信息").build(w, cx))
                                    .on_click(move |_ev, _window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            payload.clone(),
                                        ));
                                        let mut ui = cx
                                            .try_global::<ErrorAlertUiState>()
                                            .map(|u| ErrorAlertUiState {
                                                expanded_for_key: u.expanded_for_key.clone(),
                                                copied_for_key: u.copied_for_key.clone(),
                                                copy_seq: u.copy_seq,
                                            })
                                            .unwrap_or_default();
                                        ui.copy_seq = ui.copy_seq.wrapping_add(1);
                                        let seq = ui.copy_seq;
                                        ui.copied_for_key = Some(key_for_copy.clone());
                                        cx.set_global(ui);
                                        cx.refresh_windows();

                                        cx.spawn(async move |cx| {
                                            cx.background_executor()
                                                .timer(Duration::from_millis(COPY_FEEDBACK_MS))
                                                .await;
                                            cx.update(|cx| {
                                                let should_clear = cx
                                                    .try_global::<ErrorAlertUiState>()
                                                    .is_some_and(|u| u.copy_seq == seq);
                                                if should_clear {
                                                    let expanded = cx
                                                        .try_global::<ErrorAlertUiState>()
                                                        .and_then(|u| u.expanded_for_key.clone());
                                                    cx.set_global(ErrorAlertUiState {
                                                        expanded_for_key: expanded,
                                                        copied_for_key: None,
                                                        copy_seq: seq,
                                                    });
                                                    cx.refresh_windows();
                                                }
                                            });
                                        })
                                        .detach();
                                    })
                                    .child(
                                        icons::icon(if copied {
                                            semantic::CHECK
                                        } else {
                                            semantic::COPY
                                        })
                                        .size(px(14.0)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("error-alert-close")
                                    .p(px(4.0))
                                    .rounded(px(theme::RADIUS_SM))
                                    .cursor_pointer()
                                    .text_color(p.muted)
                                    .hover(|s| s.bg(deleted_pill_bg).text_color(p.text))
                                    .tooltip(|w, cx| Tooltip::new("关闭").build(w, cx))
                                    .on_click(move |_ev, _window, cx| {
                                        let next_seq = cx
                                            .try_global::<ErrorAlertUiState>()
                                            .map(|u| u.copy_seq.wrapping_add(1))
                                            .unwrap_or(1);
                                        cx.set_global(ErrorAlertUiState {
                                            expanded_for_key: None,
                                            copied_for_key: None,
                                            copy_seq: next_seq,
                                        });
                                        state_for_close.update(cx, |s: &mut GitAppState, cx: &mut Context<GitAppState>| {
                                            s.clear_error(cx);
                                        });
                                        cx.refresh_windows();
                                    })
                                    .child(icons::icon(semantic::CLOSE).size(px(14.0))),
                            ),
                    ),
            )
            .when_some(details.filter(|_| expanded), |this, text| {
                this.child(
                    div()
                        .id("error-alert-details-body")
                        .mt(px(8.0))
                        .p(px(8.0))
                        .max_h(px(128.0))
                        .overflow_y_scrollbar()
                        .rounded(px(theme::RADIUS_SM))
                        .bg(details_bg)
                        .border_1()
                        .border_color(p.border)
                        .font_family(mono_font)
                        .text_size(px(theme::FONT_SIZE_SM))
                        .text_color(p.muted)
                        .child(text),
                )
            }),
    )
}
