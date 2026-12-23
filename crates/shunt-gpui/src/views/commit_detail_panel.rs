//! 联动提交检视面板视图（1:1 复刻 `CommitDetailPanel.tsx` 与迁移规格书 3.8.4）
//!
//! - 内部使用 `h_resizable` 水平分栏（左侧默认 340px，`min 250px` / `max 560px`，
//!   右侧注入 History 模式 Diff 视图 `gpui::AnyView`，避免跨模块耦合）。
//! - 左侧涵盖：短 SHA 复制按钮、`合并提交` 徽章、可选关闭按钮、提交标题与可折叠多行正文、
//!   6 色 UTF-16 哈希首字母头像、相对/绝对时间、父提交跳转与合并提交多父基准切换器、
//!   变更文件工具栏（过滤/树与列表模式切换/全部展开折叠）、Compact Folders 文件树与右键菜单。

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, AnyView, App, AppContext, ClipboardItem, Context, Entity, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, ResizableState, h_resizable, resizable_panel};
use shunt_core::{CommitChangedFile, FileDeltaStatus};

use crate::icons::{icon, semantic};
use crate::persistence::{
    FileViewMode, MAX_SPLIT_COMMIT_DETAIL, MIN_SPLIT_COMMIT_DETAIL,
};
use crate::state::{GitAppState, NoticeKind};
use crate::theme::{
    self, AppThemeMode, DETAIL_TOOLBAR_HEIGHT, FONT_SIZE_BADGE, FONT_SIZE_BASE, FONT_SIZE_SM,
    FONT_SIZE_XS, GitPalette, RADIUS_FULL, RADIUS_SM, TREE_ROW_HEIGHT,
};
use crate::utils::file_tree::{
    BuildFileTreeOptions, FileTreeNode, build_file_tree, collect_all_dir_ids, filter_file_items,
    flatten_visible_tree, split_file_path,
};

// ============================================================================
// 时间格式化纯工具函数（CommitDetailPanel 与 CommitGraph 共享复用）
// ============================================================================

/// 公历日期时间（本地时区或 UTC 兜底）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DateTimeParts {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

/// Howard Hinnant `civil_from_days` 纯数学算法（零外部依赖，UTC 兜底）
fn civil_from_days(days_since_epoch: i64) -> (i32, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    (year as i32, m as u32, d as u32)
}

fn timestamp_to_utc(timestamp: i64) -> DateTimeParts {
    let days = timestamp.div_euclid(86_400);
    let secs_of_day = timestamp.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = (secs_of_day / 3600) as u32;
    let minute = ((secs_of_day % 3600) / 60) as u32;
    let second = (secs_of_day % 60) as u32;
    DateTimeParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

/// 将 Unix 秒时间戳转为本地日期时间（Windows MSVC 调用 UCRT `_localtime64_s`，其余平台回退 UTC）
fn timestamp_to_local(timestamp: i64) -> DateTimeParts {
    #[cfg(all(windows, target_env = "msvc"))]
    {
        #[repr(C)]
        struct CTm {
            tm_sec: i32,
            tm_min: i32,
            tm_hour: i32,
            tm_mday: i32,
            tm_mon: i32,
            tm_year: i32,
            tm_wday: i32,
            tm_yday: i32,
            tm_isdst: i32,
        }
        unsafe extern "C" {
            fn _localtime64_s(tm: *mut CTm, time: *const i64) -> i32;
        }
        if timestamp >= 0 {
            let mut tm = CTm {
                tm_sec: 0,
                tm_min: 0,
                tm_hour: 0,
                tm_mday: 0,
                tm_mon: 0,
                tm_year: 0,
                tm_wday: 0,
                tm_yday: 0,
                tm_isdst: 0,
            };
            // SAFETY: `tm` 与 `timestamp` 均为有效栈变量，满足 MSVC UCRT `_localtime64_s` 契约。
            let rc = unsafe { _localtime64_s(&mut tm, &timestamp) };
            if rc == 0 {
                return DateTimeParts {
                    year: tm.tm_year + 1900,
                    month: (tm.tm_mon + 1).max(1) as u32,
                    day: tm.tm_mday.max(1) as u32,
                    hour: tm.tm_hour.clamp(0, 23) as u32,
                    minute: tm.tm_min.clamp(0, 59) as u32,
                    second: tm.tm_sec.clamp(0, 60) as u32,
                };
            }
        }
    }
    timestamp_to_utc(timestamp)
}

/// 格式化绝对时间：`YYYY-MM-DD HH:mm:ss`
pub(crate) fn format_absolute_time(timestamp: i64) -> String {
    let dt = timestamp_to_local(timestamp);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    )
}

/// 格式化相对时间（`yearly_label = true` 时超过 1 年显示 `N 年前`，否则显示 `YYYY/M/D`）
pub(crate) fn format_relative_time(timestamp: i64, yearly_label: bool) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now.saturating_sub(timestamp);
    if diff < 60 {
        return "刚刚".to_string();
    }
    if diff < 3600 {
        return format!("{} 分钟前", diff / 60);
    }
    if diff < 86_400 {
        return format!("{} 小时前", diff / 3600);
    }
    if diff < 2_592_000 {
        return format!("{} 天前", diff / 86_400);
    }
    if diff < 31_536_000 {
        return format!("{} 个月前", diff / 2_592_000);
    }
    if yearly_label {
        format!("{} 年前", diff / 31_536_000)
    } else {
        let dt = timestamp_to_local(timestamp);
        format!("{}/{}/{}", dt.year, dt.month, dt.day)
    }
}

/// 拆分提交说明的首行摘要与多行正文
fn split_commit_message(raw_message: &str, fallback_summary: &str) -> (String, String) {
    let source = if raw_message.is_empty() {
        fallback_summary
    } else {
        raw_message
    };
    let normalized = source.replace("\r\n", "\n");
    match normalized.find('\n') {
        None => (normalized.trim().to_string(), String::new()),
        Some(idx) => {
            let subject = normalized[..idx].trim();
            let body = normalized[idx + 1..].trim_start_matches('\n').trim_end();
            let final_subject = if subject.is_empty() {
                fallback_summary.to_string()
            } else {
                subject.to_string()
            };
            (final_subject, body.to_string())
        }
    }
}

/// 提取作者首字母（大写）
fn author_initial(name: &str) -> String {
    let trimmed = name.trim();
    trimmed
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

/// 返回文件状态单字母角标与语义色
fn status_badge_style(status: FileDeltaStatus, p: &GitPalette) -> (&'static str, gpui::Hsla) {
    match status {
        FileDeltaStatus::Added => ("A", p.added),
        FileDeltaStatus::Untracked => ("U", p.added),
        FileDeltaStatus::Modified => ("M", p.modified),
        FileDeltaStatus::Deleted => ("D", p.deleted),
        FileDeltaStatus::Renamed => ("R", p.renamed),
        FileDeltaStatus::Copied => ("C", p.renamed),
        FileDeltaStatus::Conflicted => ("!", p.conflict),
    }
}

/// 构建文本 tooltip 闭包
fn text_tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let msg: SharedString = text.into();
    move |_window, cx| cx.new(|_| Tooltip::new(msg.clone())).into()
}

// ============================================================================
// 主视图：CommitDetailPanelView
// ============================================================================

/// 提交详情与变更文件面板视图（嵌入图谱下方，右侧接收外部注入的 History Diff 视图）
pub struct CommitDetailPanelView {
    state: Entity<GitAppState>,
    diff_view: AnyView,
    resizable_state: Entity<ResizableState>,
    last_persisted_width: f32,
    last_commit_sha: Option<String>,
    copied_sha: bool,
    copied_reset_task: Option<Task<()>>,
    body_expanded: bool,
    show_file_filter: bool,
    file_filter_input: Entity<InputState>,
    collapsed_dirs: HashSet<String>,
    on_jump_to_commit: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    _subscriptions: Vec<Subscription>,
}

impl CommitDetailPanelView {
    /// 创建提交详情面板视图
    pub fn new(
        state: Entity<GitAppState>,
        diff_view: AnyView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_width = state
            .read(cx)
            .split_commit_detail
            .clamp(MIN_SPLIT_COMMIT_DETAIL, MAX_SPLIT_COMMIT_DETAIL);
        let initial_sha = state.read(cx).selected_commit.as_ref().map(|c| c.sha.clone());

        let resizable_state = cx.new(|_| ResizableState::default());
        let file_filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("筛选此提交中的文件路径…")
                .clean_on_escape()
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&state, |this, state, cx| {
            let current_sha = state.read(cx).selected_commit.as_ref().map(|c| c.sha.clone());
            if current_sha != this.last_commit_sha {
                this.last_commit_sha = current_sha;
                this.body_expanded = false;
                this.show_file_filter = false;
                this.collapsed_dirs.clear();
                this.copied_sha = false;
                this.copied_reset_task = None;
            }
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(&file_filter_input, |this, _input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let _ = this;
                cx.notify();
            }
        }));

        Self {
            state,
            diff_view,
            resizable_state,
            last_persisted_width: initial_width,
            last_commit_sha: initial_sha,
            copied_sha: false,
            copied_reset_task: None,
            body_expanded: false,
            show_file_filter: false,
            file_filter_input,
            collapsed_dirs: HashSet::new(),
            on_jump_to_commit: None,
            on_close: None,
            _subscriptions: subscriptions,
        }
    }

    /// 注入点击父提交 SHA 跳转图谱行的回调
    pub fn set_on_jump_to_commit(
        &mut self,
        handler: impl Fn(String, &mut Window, &mut App) + 'static,
    ) {
        self.on_jump_to_commit = Some(Rc::new(handler));
    }

    /// 注入点击右上角关闭/折叠详情按钮的回调
    pub fn set_on_close(&mut self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_close = Some(Rc::new(handler));
    }

    /// 同步清空过滤框文本并收起筛选条（在切换提交后的交互事件中调用）
    fn clear_file_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_file_filter = false;
        self.file_filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// 复制指定文本到剪贴板并弹出信息提示
    fn copy_text(&self, text: String, notice_msg: String, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.state.update(cx, |s, cx| {
            s.show_notice(NoticeKind::Info, notice_msg, cx);
        });
    }

    /// 复制完整 SHA 并显示 1500ms 绿色 Check 图标反馈
    fn copy_commit_sha(&mut self, sha: String, short_sha: String, cx: &mut Context<Self>) {
        self.copy_text(sha, format!("已复制完整 SHA：{short_sha}"), cx);
        self.copied_sha = true;
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.copied_sha = false;
                v.copied_reset_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 渲染单个文件行（Tree / List 模式复用）
    #[allow(clippy::too_many_arguments)]
    fn render_file_row(
        &self,
        row_id: SharedString,
        file: CommitChangedFile,
        display_name: String,
        dir_hint: Option<String>,
        depth: usize,
        is_tree: bool,
        is_selected: bool,
        mode: AppThemeMode,
        p: GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let padding_left = if is_tree {
            8.0 + depth as f32 * 14.0 + 16.0
        } else {
            12.0
        };
        let (badge, badge_color) = status_badge_style(file.status, &p);
        let is_deleted = file.status == FileDeltaStatus::Deleted;
        let ext_color = theme::file_ext_color(&file.path, mode);
        let file_path_click = file.path.clone();
        let file_path_menu = file.path.clone();
        let old_path_menu = file.old_path.clone();
        let file_path_force = file.path.clone();
        let state_click = self.state.clone();
        let state_menu_copy = self.state.clone();
        let state_menu_old = self.state.clone();
        let state_menu_force = self.state.clone();
        let full_path_tip = file.path.clone();

        let mut row = div()
            .id(row_id)
            .relative()
            .w_full()
            .h(px(TREE_ROW_HEIGHT))
            .pl(px(padding_left))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .text_size(px(FONT_SIZE_SM))
            .when(is_selected, |d| d.bg(p.select).text_color(p.text))
            .when(!is_selected, |d| {
                d.text_color(p.text).hover(move |s| s.bg(p.hover))
            })
            .tooltip(text_tooltip(full_path_tip))
            .on_click(move |_ev, _window, cx| {
                let target = file_path_click.clone();
                state_click.update(cx, |s, cx| {
                    s.select_commit_file(Some(target), false, cx);
                });
            })
            .context_menu(move |menu: PopupMenu, _window, _cx| {
                let copy_path = file_path_menu.clone();
                let copy_old = old_path_menu.clone();
                let force_path = file_path_force.clone();
                let st_copy = state_menu_copy.clone();
                let st_old = state_menu_old.clone();
                let st_force = state_menu_force.clone();

                let mut m = menu.min_w(px(184.0)).item(
                    PopupMenuItem::new("复制文件路径")
                        .icon(semantic::COPY)
                        .on_click(move |_ev, _window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                            let msg = format!("已复制路径：{copy_path}");
                            st_copy.update(cx, |s, cx| {
                                s.show_notice(NoticeKind::Info, msg, cx);
                            });
                        }),
                );

                if let Some(old_p) = copy_old {
                    m = m.item(
                        PopupMenuItem::new("复制重命名前路径")
                            .icon(semantic::COPY)
                            .on_click(move |_ev, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(old_p.clone()));
                                let msg = format!("已复制旧路径：{old_p}");
                                st_old.update(cx, |s, cx| {
                                    s.show_notice(NoticeKind::Info, msg, cx);
                                });
                            }),
                    );
                }

                m.separator().item(
                    PopupMenuItem::new("强制加载完整文件差异")
                        .icon(semantic::FILE_CODE_ALT)
                        .on_click(move |_ev, _window, cx| {
                            let target = force_path.clone();
                            st_force.update(cx, |s, cx| {
                                s.select_commit_file(Some(target), true, cx);
                            });
                        }),
                )
            });

        // Tree 模式下绘制缩进垂直导引线
        if is_tree && depth > 0 {
            for lvl in 0..depth {
                row = row.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(8.0 + lvl as f32 * 14.0 + 7.0))
                        .w(px(1.0))
                        .bg(p.border_muted),
                );
            }
        }

        // 选中指示条（左侧 2px accent_em）
        if is_selected {
            row = row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.0))
                    .bg(p.accent_em),
            );
        }

        let mono_font = cx.theme().mono_font_family.clone();

        row.child(
            icon(semantic::FILE_CODE)
                .size(px(13.5))
                .text_color(ext_color)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .overflow_hidden()
                .child(
                    div()
                        .truncate()
                        .when(is_deleted, |d| d.line_through().opacity(0.85))
                        .child(display_name),
                )
                .when_some(dir_hint, |d, dir| {
                    d.child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.faint)
                            .truncate()
                            .child(dir),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.0))
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_XS))
                .when(file.is_binary, |d| {
                    d.child(
                        div()
                            .px(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(p.hover)
                            .text_color(p.muted)
                            .text_size(px(10.0))
                            .child("BIN"),
                    )
                })
                .when(!file.is_binary && file.additions > 0, |d| {
                    d.child(
                        div()
                            .text_color(p.added)
                            .child(format!("+{}", file.additions)),
                    )
                })
                .when(!file.is_binary && file.deletions > 0, |d| {
                    d.child(
                        div()
                            .text_color(p.deleted)
                            .child(format!("-{}", file.deletions)),
                    )
                }),
        )
        .child(
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .text_right()
                .text_size(px(FONT_SIZE_XS))
                .font_weight(if file.status == FileDeltaStatus::Conflicted {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(badge_color)
                .child(badge),
        )
        .into_any_element()
    }

    /// 渲染目录节点行（Compact Folders）
    fn render_dir_row(
        &self,
        dir_id: String,
        name: String,
        full_path: String,
        depth: usize,
        file_count: usize,
        is_collapsed: bool,
        p: GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let padding_left = 8.0 + depth as f32 * 14.0;
        let toggle_id = dir_id.clone();
        let view = cx.entity().clone();

        let mut row = div()
            .id(SharedString::from(format!("detail-{dir_id}")))
            .relative()
            .w_full()
            .h(px(TREE_ROW_HEIGHT))
            .pl(px(padding_left))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .text_size(px(FONT_SIZE_SM))
            .text_color(p.muted)
            .hover(move |s| s.bg(p.hover).text_color(p.text))
            .tooltip(text_tooltip(full_path))
            .on_click(move |_ev, _window, cx| {
                let id = toggle_id.clone();
                view.update(cx, |this, cx| {
                    if !this.collapsed_dirs.remove(&id) {
                        this.collapsed_dirs.insert(id);
                    }
                    cx.notify();
                });
            });

        if depth > 0 {
            for lvl in 0..depth {
                row = row.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(8.0 + lvl as f32 * 14.0 + 7.0))
                        .w(px(1.0))
                        .bg(p.border_muted),
                );
            }
        }

        row.child(
            icon(if is_collapsed {
                semantic::CHEVRON_RIGHT
            } else {
                semantic::CHEVRON_DOWN
            })
            .size(px(13.0))
            .text_color(p.faint)
            .flex_shrink_0(),
        )
        .child(
            icon(if is_collapsed {
                semantic::FOLDER
            } else {
                semantic::FOLDER_OPEN
            })
            .size(px(13.5))
            .text_color(p.muted)
            .flex_shrink_0(),
        )
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(FONT_SIZE_BADGE))
                .text_color(p.faint)
                .child(format!("{file_count}")),
        )
        .into_any_element()
    }
}

impl Render for CommitDetailPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state_read = self.state.read(cx);
        let mode = state_read.theme;
        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();

        let Some(selected_commit) = state_read.selected_commit.clone() else {
            return div()
                .size_full()
                .bg(p.bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_color(p.faint)
                .child(icon(semantic::GIT_COMMIT).size(px(32.0)).opacity(0.6))
                .child(
                    div()
                        .text_size(px(FONT_SIZE_SM))
                        .child("在上方提交图谱中选择任意提交以检视详情与历史差异"),
                )
                .into_any_element();
        };

        let commit_detail = state_read.commit_detail.clone();
        let detail_loading = state_read.commit_detail_loading;
        let commit_parent_index = state_read.commit_parent_index;
        let selected_file_path = state_read.selected_commit_file_path.clone();
        let file_view_mode = state_read.file_view_mode;
        let split_width = state_read
            .split_commit_detail
            .clamp(MIN_SPLIT_COMMIT_DETAIL, MAX_SPLIT_COMMIT_DETAIL);

        // 提取元数据（详情尚未加载完时先回退 CommitNode）
        let author_name = commit_detail
            .as_ref()
            .map(|d| d.author_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| selected_commit.author_name.clone());
        let author_email = commit_detail
            .as_ref()
            .map(|d| d.author_email.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| selected_commit.author_email.clone());
        let committer_name = commit_detail
            .as_ref()
            .map(|d| d.committer_name.clone())
            .unwrap_or_default();
        let timestamp = commit_detail
            .as_ref()
            .map(|d| d.timestamp)
            .filter(|&t| t != 0)
            .unwrap_or(selected_commit.timestamp);
        let parent_shas = commit_detail
            .as_ref()
            .map(|d| d.parent_shas.clone())
            .unwrap_or_else(|| selected_commit.parent_shas.clone());
        let is_merge = commit_detail
            .as_ref()
            .map(|d| d.is_merge)
            .unwrap_or(false)
            || parent_shas.len() > 1;
        let compared_parent_sha = commit_detail
            .as_ref()
            .and_then(|d| d.compared_parent_sha.clone());
        let changed_files = commit_detail
            .as_ref()
            .map(|d| d.changed_files.clone())
            .unwrap_or_default();
        let total_additions = commit_detail.as_ref().map(|d| d.total_additions).unwrap_or(0);
        let total_deletions = commit_detail.as_ref().map(|d| d.total_deletions).unwrap_or(0);

        let raw_msg = commit_detail
            .as_ref()
            .map(|d| d.message.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(selected_commit.message.as_str());
        let (subject, body) = split_commit_message(raw_msg, &selected_commit.summary);
        let body_line_count = if body.is_empty() {
            0
        } else {
            body.lines().count()
        };

        let (av_bg, av_fg, av_border) = theme::avatar_colors(&author_name);
        let initial = author_initial(&author_name);
        // 切换提交时已重置 show_file_filter=false（observe 中无 Window 无法直接调 set_value），
        // 仅在筛选条展开时读取过滤文本，防止上一提交的残留关键字影响新提交的文件列表。
        let filter_query = if self.show_file_filter {
            self.file_filter_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        let has_filter = !filter_query.trim().is_empty();

        // 预先构建文件树（用于渲染与全部折叠收集目录 ID）
        let tree_nodes = build_file_tree(
            &changed_files,
            &BuildFileTreeOptions {
                compact_folders: true,
                filter: if has_filter {
                    Some(filter_query.clone())
                } else {
                    None
                },
            },
        );
        let all_dir_ids = collect_all_dir_ids(&tree_nodes);

        // ====================================================================
        // 左栏顶部：元信息摘要
        // ====================================================================
        let sha_full = selected_commit.sha.clone();
        let sha_short = selected_commit.short_sha.clone();
        let sha_full_tip = sha_full.clone();
        let copied_sha = self.copied_sha;
        let view_copy = cx.entity().clone();
        let view_body = cx.entity().clone();
        let on_close = self.on_close.clone();

        let meta_section = div()
            .w_full()
            .px(px(12.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(p.border)
            .bg(p.panel)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            // 顶行：短 SHA 复制按钮 + 合并提交徽章 + 关闭下栏按钮
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .min_w_0()
                            .child(
                                div()
                                    .id("detail-copy-sha-btn")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .hover(move |s| s.border_color(p.accent_em))
                                    .font_family(mono_font.clone())
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .tooltip(text_tooltip(format!("点击复制完整 SHA：{sha_full_tip}")))
                                    .on_click(move |_ev, _window, cx| {
                                        let full = sha_full.clone();
                                        let short = sha_short.clone();
                                        view_copy.update(cx, |this, cx| {
                                            this.copy_commit_sha(full, short, cx);
                                        });
                                    })
                                    .child(
                                        icon(if copied_sha {
                                            semantic::CHECK
                                        } else {
                                            semantic::COPY
                                        })
                                        .size(px(12.0))
                                        .text_color(if copied_sha { p.added } else { p.faint }),
                                    )
                                    .child(selected_commit.short_sha.clone()),
                            )
                            .when(is_merge, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(p.renamed_bg)
                                        .border_1()
                                        .border_color(gpui::Hsla { a: 0.30, ..p.renamed })
                                        .text_size(px(FONT_SIZE_XS))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(p.renamed)
                                        .child(icon(semantic::GIT_MERGE).size(px(12.0)))
                                        .child("合并提交"),
                                )
                            }),
                    )
                    .when_some(on_close, |d, close_cb| {
                        d.child(
                            div()
                                .id("detail-close-btn")
                                .p(px(4.0))
                                .rounded(px(RADIUS_SM))
                                .text_color(p.muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.hover).text_color(p.text))
                                .tooltip(text_tooltip("隐藏提交详情面板"))
                                .on_click(move |_ev, window, cx| {
                                    close_cb(window, cx);
                                })
                                .child(icon(semantic::CLOSE).size(px(14.0))),
                        )
                    }),
            )
            // 提交标题与可折叠多行正文
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_BASE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(subject),
                    )
                    .when(!body.is_empty(), |d| {
                        let expanded = self.body_expanded;
                        d.when(expanded, |d2| {
                            d2.child(
                                div()
                                    .id("detail-body-scroll")
                                    .w_full()
                                    .max_h(px(144.0))
                                    .overflow_y_scrollbar()
                                    .p(px(8.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border_muted)
                                    .font_family(mono_font.clone())
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.muted)
                                    .child(body.clone()),
                            )
                        })
                        .child(
                            div()
                                .id("detail-toggle-body-btn")
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(FONT_SIZE_XS))
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_click(move |_ev, _window, cx| {
                                    view_body.update(cx, |this, cx| {
                                        this.body_expanded = !this.body_expanded;
                                        cx.notify();
                                    });
                                })
                                .child(
                                    icon(if expanded {
                                        semantic::CHEVRON_UP
                                    } else {
                                        semantic::CHEVRON_DOWN
                                    })
                                    .size(px(12.0)),
                                )
                                .child(if expanded {
                                    "收起提交正文".to_string()
                                } else {
                                    format!("展开完整提交说明（{body_line_count} 行）")
                                }),
                        )
                    }),
            )
            // 作者首字母 6 色哈希头像 + 邮箱 + 相对/绝对时间
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        div()
                            .size(px(24.0))
                            .mt(px(2.0))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_FULL))
                            .bg(av_bg)
                            .border_1()
                            .border_color(av_border)
                            .text_color(av_fg)
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(initial),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(FONT_SIZE_SM))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.text)
                                            .truncate()
                                            .child(author_name.clone()),
                                    )
                                    .when(!author_email.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(p.faint)
                                                .truncate()
                                                .child(format!("<{author_email}>")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(8.0))
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(p.faint)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(icon(semantic::CLOCK).size(px(12.0)))
                                            .child(format_relative_time(timestamp, true)),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono_font.clone())
                                            .text_size(px(FONT_SIZE_BADGE))
                                            .child(format_absolute_time(timestamp)),
                                    )
                                    .when(
                                        !committer_name.is_empty() && committer_name != author_name,
                                        |d| {
                                            d.child(
                                                div()
                                                    .text_color(p.muted)
                                                    .truncate()
                                                    .child(format!("· 提交者：{committer_name}")),
                                            )
                                        },
                                    ),
                            ),
                    ),
            )
            // 父提交跳转与 Merge 提交父基准切换器
            .child(
                div()
                    .w_full()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(p.border_muted)
                    .child(if parent_shas.is_empty() {
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.faint)
                            .child("初始提交（无父提交）")
                            .into_any_element()
                    } else if is_merge {
                        let active_parent_idx = commit_parent_index.unwrap_or(0);
                        let mut parent_buttons = div().flex().items_center().flex_wrap().gap(px(6.0));
                        for (idx, p_sha) in parent_shas.iter().enumerate() {
                            let is_active = active_parent_idx == idx;
                            let short_p: String = p_sha.chars().take(7).collect();
                            let state_switch = self.state.clone();
                            let jump_cb = self.on_jump_to_commit.clone();
                            let jump_sha = p_sha.clone();
                            let full_sha_tip = p_sha.clone();
                            let short_p_tip = short_p.clone();

                            let pill = div()
                                .flex()
                                .items_center()
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .overflow_hidden()
                                .font_family(mono_font.clone())
                                .text_size(px(FONT_SIZE_XS))
                                .when(is_active, |d| {
                                    d.bg(p.accent_em)
                                        .border_color(p.accent_em)
                                        .text_color(gpui::rgb(0xFFFFFF))
                                })
                                .when(!is_active, |d| {
                                    d.bg(p.bg)
                                        .border_color(p.border)
                                        .text_color(p.muted)
                                        .hover(move |s| s.text_color(p.text).border_color(p.faint))
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(format!("detail-parent-switch-{idx}")))
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .cursor_pointer()
                                        .tooltip(text_tooltip(format!(
                                            "切换差异基准为父提交 {} ({full_sha_tip})",
                                            idx + 1
                                        )))
                                        .on_click(move |_ev, _window, cx| {
                                            state_switch.update(cx, |s, cx| {
                                                s.set_commit_parent_index(idx, cx);
                                            });
                                        })
                                        .child(format!("父{} ({short_p})", idx + 1)),
                                )
                                .when_some(jump_cb, |d, cb| {
                                    d.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "detail-parent-jump-{idx}"
                                            )))
                                            .px(px(4.0))
                                            .py(px(2.0))
                                            .border_l_1()
                                            .border_color(if is_active {
                                                gpui::rgba(0xFFFFFF40).into()
                                            } else {
                                                p.border
                                            })
                                            .cursor_pointer()
                                            .tooltip(text_tooltip(format!(
                                                "在图谱中定位至父提交 {short_p_tip}"
                                            )))
                                            .on_click(move |_ev, window, cx| {
                                                cx.stop_propagation();
                                                cb(jump_sha.clone(), window, cx);
                                            })
                                            .child(icon(semantic::ARROW_UP_RIGHT).size(px(12.0))),
                                    )
                                });
                            parent_buttons = parent_buttons.child(pill);
                        }

                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(p.muted)
                                    .child("对比父提交：")
                                    .when_some(compared_parent_sha, |d, cmp_sha| {
                                        let short_cmp: String = cmp_sha.chars().take(7).collect();
                                        d.child(
                                            div()
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_BADGE))
                                                .text_color(p.faint)
                                                .child(format!("当前对比 {short_cmp}")),
                                        )
                                    }),
                            )
                            .child(parent_buttons)
                            .into_any_element()
                    } else {
                        let parent_sha = parent_shas[0].clone();
                        let short_p: String = parent_sha.chars().take(7).collect();
                        let full_tip = parent_sha.clone();
                        let jump_cb = self.on_jump_to_commit.clone();

                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.muted)
                            .child("父提交：")
                            .child(
                                div()
                                    .id("detail-single-parent-jump")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .font_family(mono_font.clone())
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.border_color(p.accent_em).text_color(p.accent)
                                    })
                                    .tooltip(text_tooltip(format!("点击跳转至父提交 {full_tip}")))
                                    .on_click(move |_ev, window, cx| {
                                        if let Some(cb) = &jump_cb {
                                            cb(parent_sha.clone(), window, cx);
                                        }
                                    })
                                    .child(
                                        icon(semantic::CORNER_DOWN_RIGHT)
                                            .size(px(12.0))
                                            .text_color(p.faint),
                                    )
                                    .child(short_p),
                            )
                            .into_any_element()
                    }),
            );

        // ====================================================================
        // 左栏中部：变更文件工具栏（32px）与可选过滤输入条
        // ====================================================================
        let view_toggle_filter = cx.entity().clone();
        let state_view_mode = self.state.clone();
        let view_expand = cx.entity().clone();
        let view_collapse = cx.entity().clone();
        let all_dir_ids_for_collapse = all_dir_ids.clone();
        let filter_active = self.show_file_filter || has_filter;

        let files_toolbar = div()
            .w_full()
            .h(px(DETAIL_TOOLBAR_HEIGHT))
            .px(px(10.0))
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.muted)
                            .child("变更文件"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(RADIUS_FULL))
                            .bg(p.hover)
                            .font_family(mono_font.clone())
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.text)
                            .child(format!("{}", changed_files.len())),
                    )
                    .when(commit_detail.is_some(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .font_family(mono_font.clone())
                                .text_size(px(FONT_SIZE_XS))
                                .child(
                                    div()
                                        .text_color(p.added)
                                        .child(format!("+{total_additions}")),
                                )
                                .child(
                                    div()
                                        .text_color(p.deleted)
                                        .child(format!("-{total_deletions}")),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("detail-filter-toggle-btn")
                            .p(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .cursor_pointer()
                            .when(filter_active, |d| d.bg(p.select).text_color(p.accent))
                            .when(!filter_active, |d| {
                                d.text_color(p.muted)
                                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                            })
                            .tooltip(text_tooltip("过滤变更文件路径"))
                            .on_click(move |_ev, window, cx| {
                                view_toggle_filter.update(cx, |this, cx| {
                                    if this.show_file_filter {
                                        this.clear_file_filter(window, cx);
                                    } else {
                                        this.show_file_filter = true;
                                        this.file_filter_input.update(cx, |s, cx| {
                                            s.set_value("", window, cx);
                                            s.focus(window, cx);
                                        });
                                        cx.notify();
                                    }
                                });
                            })
                            .child(icon(semantic::SEARCH).size(px(14.0))),
                    )
                    .child(
                        div()
                            .id("detail-view-mode-btn")
                            .p(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .text_color(p.muted)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.hover).text_color(p.text))
                            .tooltip(text_tooltip(if file_view_mode == FileViewMode::Tree {
                                "切换为扁平列表视图"
                            } else {
                                "切换为目录树视图 (Compact Folders)"
                            }))
                            .on_click(move |_ev, _window, cx| {
                                let next = if file_view_mode == FileViewMode::Tree {
                                    FileViewMode::List
                                } else {
                                    FileViewMode::Tree
                                };
                                state_view_mode.update(cx, |s, cx| {
                                    s.set_file_view_mode(next, cx);
                                });
                            })
                            .child(
                                icon(if file_view_mode == FileViewMode::Tree {
                                    semantic::VIEW_LIST
                                } else {
                                    semantic::VIEW_TREE
                                })
                                .size(px(14.0)),
                            ),
                    )
                    .when(
                        file_view_mode == FileViewMode::Tree && !changed_files.is_empty(),
                        |d| {
                            d.child(
                                div()
                                    .id("detail-expand-all-btn")
                                    .p(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                                    .tooltip(text_tooltip("展开全部目录"))
                                    .on_click(move |_ev, _window, cx| {
                                        view_expand.update(cx, |this, cx| {
                                            this.collapsed_dirs.clear();
                                            cx.notify();
                                        });
                                    })
                                    .child(icon(semantic::CHEVRONS_UP_DOWN).size(px(14.0))),
                            )
                            .child(
                                div()
                                    .id("detail-collapse-all-btn")
                                    .p(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                                    .tooltip(text_tooltip("折叠全部目录"))
                                    .on_click(move |_ev, _window, cx| {
                                        let ids = all_dir_ids_for_collapse.clone();
                                        view_collapse.update(cx, |this, cx| {
                                            this.collapsed_dirs = ids.into_iter().collect();
                                            cx.notify();
                                        });
                                    })
                                    .child(icon(semantic::CHEVRONS_DOWN_UP).size(px(14.0))),
                            )
                        },
                    ),
            );

        let view_esc = cx.entity().clone();
        let filter_bar = self.show_file_filter.then(|| {
            div()
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(p.border_muted)
                .bg(p.bg)
                .flex_shrink_0()
                .on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "escape" {
                        view_esc.update(cx, |this, cx| {
                            this.clear_file_filter(window, cx);
                        });
                    }
                })
                .child(
                    Input::new(&self.file_filter_input)
                        .cleanable(true)
                        .prefix(icon(semantic::SEARCH).size(px(12.0)).text_color(p.faint)),
                )
        });

        // ====================================================================
        // 左栏主体：变更文件树 / 列表
        // ====================================================================
        let files_content: AnyElement = if detail_loading {
            div()
                .size_full()
                .py(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.muted)
                .child(icon(semantic::LOADER_SPIN).size(px(14.0)).text_color(p.accent))
                .child("正在加载变更文件…")
                .into_any_element()
        } else if file_view_mode == FileViewMode::Tree {
            let effective_collapsed = if has_filter {
                HashSet::new()
            } else {
                self.collapsed_dirs.clone()
            };
            let visible = flatten_visible_tree(&tree_nodes, &effective_collapsed);
            if visible.is_empty() {
                div()
                    .w_full()
                    .py(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(FONT_SIZE_SM))
                    .text_color(p.faint)
                    .child(if has_filter {
                        "没有匹配筛选条件的文件"
                    } else {
                        "此提交没有文件变更记录"
                    })
                    .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(visible.len());
                for node in visible {
                    match node {
                        FileTreeNode::Dir(dir) => {
                            let is_collapsed = effective_collapsed.contains(&dir.id);
                            rows.push(self.render_dir_row(
                                dir.id.clone(),
                                dir.name.clone(),
                                dir.full_path.clone(),
                                dir.depth,
                                dir.file_count,
                                is_collapsed,
                                p,
                                cx,
                            ));
                        }
                        FileTreeNode::File(file_node) => {
                            let is_selected =
                                selected_file_path.as_deref() == Some(file_node.full_path.as_str());
                            rows.push(self.render_file_row(
                                SharedString::from(format!("detail-tree-{}", file_node.id)),
                                file_node.item.clone(),
                                file_node.name.clone(),
                                None,
                                file_node.depth,
                                true,
                                is_selected,
                                mode,
                                p,
                                cx,
                            ));
                        }
                    }
                }
                div()
                    .w_full()
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element()
            }
        } else {
            let filtered = filter_file_items(
                &changed_files,
                if has_filter {
                    Some(filter_query.as_str())
                } else {
                    None
                },
            );
            if filtered.is_empty() {
                div()
                    .w_full()
                    .py(px(24.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(FONT_SIZE_SM))
                    .text_color(p.faint)
                    .child(if has_filter {
                        "没有匹配筛选条件的文件"
                    } else {
                        "此提交没有文件变更记录"
                    })
                    .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(filtered.len());
                for (ix, item) in filtered.into_iter().enumerate() {
                    let parts = split_file_path(&item.path);
                    let dir_hint = (!parts.dir_path.is_empty()).then_some(parts.dir_path);
                    let is_selected =
                        selected_file_path.as_deref() == Some(item.path.as_str());
                    rows.push(self.render_file_row(
                        SharedString::from(format!("detail-list-{ix}-{}", item.path)),
                        item,
                        parts.file_name,
                        dir_hint,
                        0,
                        false,
                        is_selected,
                        mode,
                        p,
                        cx,
                    ));
                }
                div()
                    .w_full()
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element()
            }
        };

        let left_pane = div()
            .size_full()
            .bg(p.panel)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(meta_section)
            .child(files_toolbar)
            .when_some(filter_bar, |d, bar| d.child(bar))
            .child(
                div()
                    .id("detail-files-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(files_content),
            );

        // 右栏直接挂载外部注入的 History 模式 Diff 视图
        let right_pane = div()
            .size_full()
            .min_w(px(280.0))
            .bg(p.bg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.diff_view.clone());

        let view_resize = cx.entity().clone();
        let state_resize = self.state.clone();

        h_resizable("shunt-split-commit-detail")
            .with_state(&self.resizable_state)
            .on_resize(move |rs, _window, cx| {
                let Some(first_px) = rs.read(cx).sizes().first().copied() else {
                    return;
                };
                let raw_w = f32::from(first_px).round().clamp(
                    MIN_SPLIT_COMMIT_DETAIL,
                    MAX_SPLIT_COMMIT_DETAIL,
                );
                let should_persist = (view_resize.read(cx).last_persisted_width - raw_w).abs() >= 1.0;
                if should_persist {
                    view_resize.update(cx, |v, _| {
                        v.last_persisted_width = raw_w;
                    });
                    state_resize.update(cx, |s, cx| {
                        s.set_split_commit_detail(raw_w, cx);
                    });
                }
            })
            .child(
                resizable_panel()
                    .size(px(split_width))
                    .size_range(px(MIN_SPLIT_COMMIT_DETAIL)..px(MAX_SPLIT_COMMIT_DETAIL))
                    .flex_none()
                    .child(left_pane),
            )
            .child(resizable_panel().child(right_pane))
            .into_any_element()
    }
}
