//! VS Code / Fork 风格侧边栏视图（1:1 迁移自 `src/components/Sidebar/Sidebar.tsx`）
//!
//! 承载当前仓库的四大可折叠核心资产分组：
//! 1. 本地分支树（按 `/` 构建逐层目录树，支持新建、切换、合并、内联重命名、两段式 `-d` → `-D` 安全删除）
//! 2. 远端分支树（按 `/` 构建逐层目录树，支持一键检出跟踪与合并）
//! 3. 标签列表（Tags：区分附注/轻量标签，支持新建、检出提交、基于标签建分支与删除确认）
//! 4. 储藏列表（Stashes：支持新建、展开查看文件清单与状态角标、Apply / Pop / Drop）

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, ElementId, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
    prelude::FluentBuilder as _,
};
use gpui_component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::tooltip::Tooltip;
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size, WindowExt as _, h_flex, v_flex,
};
use gpui_kit_assets::IconName;
use shunt_core::git::error::{GitError, GitErrorCode};
use shunt_core::git::types::{
    BranchItem, CommitChangedFile, FileDeltaStatus, StashEntry, TagItem,
};

use crate::icons::{self, semantic};
use crate::state::{GitAppState, NoticeKind};
use crate::theme::{
    self, FONT_SIZE_MICRO, FONT_SIZE_SM, FONT_SIZE_XS, GitPalette, RADIUS_FULL, RADIUS_MD,
    RADIUS_SM, SIDEBAR_ROW_HEIGHT,
};
use crate::utils::file_tree::natural_compare;

/// 分支树缩进基础值与每层步进（px）
const TREE_BASE_INDENT: f32 = 8.0;
const TREE_INDENT_STEP: f32 = 12.0;

// ============================================================================
// 分支目录树数据结构与纯函数算法
// ============================================================================

#[derive(Debug, Clone)]
struct BranchTreeDir {
    id: String,
    name: String,
    full_path: String,
    children: Vec<BranchTreeNode>,
    branch_count: usize,
    depth: usize,
}

#[derive(Debug, Clone)]
struct BranchTreeLeaf {
    id: String,
    /// 去除父级目录前缀后的短分支名
    short_name: String,
    /// 完整分支名（如 `feature/diff-viewer`）
    full_name: String,
    is_current: bool,
    is_remote: bool,
    meta: Option<BranchItem>,
    depth: usize,
}

#[derive(Debug, Clone)]
enum BranchTreeNode {
    Dir(BranchTreeDir),
    Branch(BranchTreeLeaf),
}

impl BranchTreeNode {
    fn depth(&self) -> usize {
        match self {
            Self::Dir(d) => d.depth,
            Self::Branch(b) => b.depth,
        }
    }
}

struct MutableBranchDir {
    name: String,
    full_path: String,
    dirs: BTreeMap<String, MutableBranchDir>,
    leaves: Vec<PendingBranchLeaf>,
}

struct PendingBranchLeaf {
    short_name: String,
    full_name: String,
    is_current: bool,
    is_remote: bool,
    meta: Option<BranchItem>,
}

fn finalize_branch_dir(dir: MutableBranchDir, prefix: &str, depth: usize) -> BranchTreeDir {
    let mut child_dirs: Vec<BranchTreeDir> = dir
        .dirs
        .into_values()
        .map(|sub| finalize_branch_dir(sub, prefix, depth + 1))
        .collect();
    child_dirs.sort_by(|a, b| natural_compare(&a.name, &b.name));

    let mut leaves = dir.leaves;
    leaves.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| natural_compare(&a.short_name, &b.short_name))
    });
    let child_leaves: Vec<BranchTreeLeaf> = leaves
        .into_iter()
        .map(|l| BranchTreeLeaf {
            id: format!("{prefix}:branch:{}", l.full_name),
            short_name: l.short_name,
            full_name: l.full_name,
            is_current: l.is_current,
            is_remote: l.is_remote,
            meta: l.meta,
            depth: depth + 1,
        })
        .collect();

    let branch_count =
        child_leaves.len() + child_dirs.iter().map(|d| d.branch_count).sum::<usize>();

    let mut children = Vec::with_capacity(child_dirs.len() + child_leaves.len());
    children.extend(child_dirs.into_iter().map(BranchTreeNode::Dir));
    children.extend(child_leaves.into_iter().map(BranchTreeNode::Branch));

    BranchTreeDir {
        id: format!("{prefix}:dir:{}", dir.full_path),
        name: dir.name,
        full_path: dir.full_path,
        children,
        branch_count,
        depth,
    }
}

/// 按 `/` 拆分构建可逐层折叠的分支目录树（不做 Compact Folders 压合）
///
/// 排序规则对齐原前端 `Sidebar.tsx`：
/// - 根层直属分支排在文件夹之前（如 `main` 位于 `feature/` 之上）
/// - 子目录内文件夹排在直属分支之前
/// - 当前分支置顶，其余按自然数字序升序排列
fn build_branch_tree(
    raw_branches: &[String],
    prefix: &str,
    is_remote: bool,
    current_branch: Option<&str>,
    meta_map: Option<&HashMap<&str, &BranchItem>>,
    filter: &str,
) -> Vec<BranchTreeNode> {
    let kw = filter.trim().to_lowercase();
    let mut root = MutableBranchDir {
        name: String::new(),
        full_path: String::new(),
        dirs: BTreeMap::new(),
        leaves: Vec::new(),
    };

    for full_name in raw_branches {
        if !kw.is_empty() && !full_name.to_lowercase().contains(&kw) {
            continue;
        }

        let meta = meta_map.and_then(|m| m.get(full_name.as_str()).copied().cloned());
        let is_current = !is_remote
            && meta
                .as_ref()
                .map(|m| m.is_current)
                .unwrap_or_else(|| current_branch == Some(full_name.as_str()));

        let segments: Vec<&str> = full_name.split('/').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            continue;
        }

        let mut cursor = &mut root;
        let mut path_parts: Vec<&str> = Vec::with_capacity(segments.len().saturating_sub(1));
        for seg in &segments[..segments.len() - 1] {
            path_parts.push(seg);
            let dir_path = path_parts.join("/");
            cursor = cursor
                .dirs
                .entry((*seg).to_string())
                .or_insert_with(|| MutableBranchDir {
                    name: (*seg).to_string(),
                    full_path: dir_path,
                    dirs: BTreeMap::new(),
                    leaves: Vec::new(),
                });
        }

        cursor.leaves.push(PendingBranchLeaf {
            short_name: segments[segments.len() - 1].to_string(),
            full_name: full_name.clone(),
            is_current,
            is_remote,
            meta,
        });
    }

    let mut top_dirs: Vec<BranchTreeDir> = root
        .dirs
        .into_values()
        .map(|sub| finalize_branch_dir(sub, prefix, 0))
        .collect();
    top_dirs.sort_by(|a, b| natural_compare(&a.name, &b.name));

    let mut top_leaves = root.leaves;
    top_leaves.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| natural_compare(&a.short_name, &b.short_name))
    });

    let mut result = Vec::with_capacity(top_leaves.len() + top_dirs.len());
    for l in top_leaves {
        result.push(BranchTreeNode::Branch(BranchTreeLeaf {
            id: format!("{prefix}:branch:{}", l.full_name),
            short_name: l.short_name,
            full_name: l.full_name,
            is_current: l.is_current,
            is_remote: l.is_remote,
            meta: l.meta,
            depth: 0,
        }));
    }
    result.extend(top_dirs.into_iter().map(BranchTreeNode::Dir));
    result
}

fn count_branch_nodes(nodes: &[BranchTreeNode]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            BranchTreeNode::Dir(d) => d.branch_count,
            BranchTreeNode::Branch(_) => 1,
        })
        .sum()
}

// ============================================================================
// 纯工具辅助函数
// ============================================================================

#[inline]
fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: (color.a * alpha).clamp(0.0, 1.0),
        ..color
    }
}

#[inline]
fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 将 Unix 秒时间戳转换为 `YYYY/M/D`（Howard Hinnant 公历算法，UTC，零额外依赖）
fn format_utc_date(timestamp: i64) -> String {
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y}/{m}/{d}")
}

/// 格式化相对时间（对齐原前端 `formatRelativeTime`）
fn format_relative_time(timestamp: i64, now_secs: i64) -> String {
    let diff = (now_secs - timestamp).max(0);
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3_600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86_400 {
        format!("{} 小时前", diff / 3_600)
    } else if diff < 2_592_000 {
        format!("{} 天前", diff / 86_400)
    } else {
        format_utc_date(timestamp)
    }
}

/// 判定删除分支错误是否为“包含未合并提交”错误（兼容错误码与中英文文案）
fn is_branch_not_merged_error(err: &GitError) -> bool {
    if err.code == GitErrorCode::BranchNotMerged {
        return true;
    }
    let combined = format!(
        "{} {}",
        err.details.as_deref().unwrap_or(""),
        err.message
    )
    .to_lowercase();
    combined.contains("not fully merged") || combined.contains("未合并")
}

/// 从错误文本中解析未合并提交数（兼容 `UNMERGED_COUNT:N` 与 `包含 N 个未合并`）
fn parse_unmerged_count(text: &str) -> Option<usize> {
    // 1. 优先匹配忽略大小写的 `UNMERGED_COUNT:<digits>`
    const MARKER: &str = "unmerged_count:";
    let lower = text.to_ascii_lowercase();
    if let Some(pos) = lower.find(MARKER) {
        // 避免误切 UTF-8 字符边界：直接在原文本同长度字节区间按 ASCII 扫描
        let start = pos + MARKER.len();
        let digits: String = text
            .get(start..)
            .unwrap_or("")
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<usize>() {
            return Some(n);
        }
    }

    // 2. 回退匹配 `包含\s*(\d+)\s*个未合并`
    let mut rest = text;
    while let Some(pos) = rest.find("包含") {
        let after = &rest[pos + "包含".len()..];
        let trimmed = after.trim_start();
        let digits_len = trimmed
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits_len > 0 {
            let num_str = &trimmed[..digits_len];
            let tail = trimmed[digits_len..].trim_start();
            if tail.starts_with("个未合并") {
                if let Ok(n) = num_str.parse::<usize>() {
                    return Some(n);
                }
            }
        }
        rest = after;
    }

    None
}

/// Stash 文件变更状态单字母角标与语义颜色
fn file_status_badge(status: FileDeltaStatus, p: &GitPalette) -> (&'static str, Hsla) {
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

fn copy_with_notice(
    state: &Entity<GitAppState>,
    text: String,
    label: &'static str,
    cx: &mut App,
) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    state.update(cx, |s, cx| {
        s.show_notice(NoticeKind::Info, format!("已复制{label}：{text}"), cx);
    });
}

// ============================================================================
// 二次确认与两段式删除分支弹窗（AlertDialog）
// ============================================================================

/// 打开高危第 2 段强制删除分支确认弹窗（`-D`）
fn open_force_delete_branch_dialog(
    state: Entity<GitAppState>,
    branch_name: String,
    unmerged_count: Option<usize>,
    p: GitPalette,
    window: &mut Window,
    cx: &mut App,
) {
    let description = match unmerged_count {
        Some(n) => format!(
            "分支 \"{branch_name}\" 包含 {n} 个尚未合并到当前分支的提交！强制删除 (-D) 将丢失这些提交引用，确定继续吗？"
        ),
        None => format!(
            "分支 \"{branch_name}\" 包含尚未合并到当前分支的提交！强制删除 (-D) 将丢失这些提交引用，确定继续吗？"
        ),
    };
    let warning_banner = "高危警告：强制删除未合并分支后，相关提交将变成悬空对象，仅能通过 git reflog 尝试恢复。";
    let bn_confirm = branch_name.clone();

    window.open_alert_dialog(cx, move |alert, _window, _cx| {
        let state_ok = state.clone();
        let bn = bn_confirm.clone();
        alert
            .centered()
            .width(px(448.0))
            .icon(
                icons::icon(semantic::ALERT_TRIANGLE)
                    .with_size(Size::Small)
                    .text_color(p.deleted),
            )
            .title("分支包含未合并提交")
            .description(description.clone())
            .child(
                h_flex()
                    .mx_4()
                    .mb_2()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_start()
                    .rounded(px(RADIUS_MD))
                    .bg(p.deleted_bg)
                    .border_1()
                    .border_color(with_alpha(p.deleted, 0.40))
                    .child(
                        icons::icon(semantic::ALERT_TRIANGLE)
                            .with_size(Size::XSmall)
                            .text_color(p.deleted)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.deleted)
                            .child(warning_banner),
                    ),
            )
            .confirm()
            .show_cancel(true)
            .cancel_text("取消")
            .ok_text("确认强制删除 (-D)")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_ev, _window, cx| {
                let target = bn.clone();
                let task = state_ok.update(cx, |s, cx| s.delete_branch(target, true, cx));
                task.detach();
                true
            })
    });
}

/// 打开第 1 段安全删除本地分支确认弹窗（`-d`，捕获 `BranchNotMerged` 自动升级为第 2 段 `-D`）
fn open_delete_branch_dialog(
    state: Entity<GitAppState>,
    branch_name: String,
    p: GitPalette,
    window: &mut Window,
    cx: &mut App,
) {
    let description = format!(
        "确定要删除本地分支 \"{branch_name}\" 吗？系统将先执行安全合并校验 (-d)。"
    );
    let bn_confirm = branch_name.clone();

    window.open_alert_dialog(cx, move |alert, _window, _cx| {
        let state_ok = state.clone();
        let bn = bn_confirm.clone();
        alert
            .centered()
            .width(px(448.0))
            .title("删除本地分支？")
            .description(description.clone())
            .confirm()
            .show_cancel(true)
            .cancel_text("取消")
            .ok_text("确认删除")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_ev, window, cx| {
                let target = bn.clone();
                let state_for_task = state_ok.clone();
                let task = state_ok.update(cx, |s, cx| s.delete_branch(target.clone(), false, cx));

                window
                    .spawn(cx, async move |cx| {
                        if let Err(err) = task.await {
                            if is_branch_not_merged_error(&err) {
                                let combined = format!(
                                    "{} {}",
                                    err.details.as_deref().unwrap_or(""),
                                    err.message
                                );
                                let unmerged_count = parse_unmerged_count(&combined);
                                let _ = cx.update(|window, cx| {
                                    // 清除顶部全局错误横幅，无缝升级为高危二次确认弹窗
                                    state_for_task.update(cx, |s, cx| s.clear_error(cx));
                                    open_force_delete_branch_dialog(
                                        state_for_task.clone(),
                                        target,
                                        unmerged_count,
                                        p,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }
                    })
                    .detach();

                true
            })
    });
}

/// 打开删除本地标签二次确认弹窗
fn open_delete_tag_dialog(
    state: Entity<GitAppState>,
    tag_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let description =
        format!("确定要删除标签 \"{tag_name}\" 吗？此操作仅移除本地标签引用，不会删除提交对象。");
    let tn_confirm = tag_name.clone();

    window.open_alert_dialog(cx, move |alert, _window, _cx| {
        let state_ok = state.clone();
        let tn = tn_confirm.clone();
        alert
            .centered()
            .width(px(448.0))
            .title("删除本地标签？")
            .description(description.clone())
            .confirm()
            .show_cancel(true)
            .cancel_text("取消")
            .ok_text("确认删除")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_ev, _window, cx| {
                let name = tn.clone();
                state_ok.update(cx, |s, cx| s.delete_tag(name, cx));
                true
            })
    });
}

/// 打开丢弃储藏二次确认弹窗
fn open_drop_stash_dialog(
    state: Entity<GitAppState>,
    entry: StashEntry,
    p: GitPalette,
    window: &mut Window,
    cx: &mut App,
) {
    let title = format!("删除储藏 {}？", entry.ref_name);
    let description = format!(
        "确定要永久丢弃 \"{}\" 吗？该储藏条目中的工作区快照将被移除。",
        entry.message
    );
    let warning_banner = "警告：丢弃储藏后，该条储藏中未提交的代码快照将无法直接找回。";
    let stash_index = entry.index;

    window.open_alert_dialog(cx, move |alert, _window, _cx| {
        let state_ok = state.clone();
        alert
            .centered()
            .width(px(448.0))
            .icon(
                icons::icon(semantic::ALERT_TRIANGLE)
                    .with_size(Size::Small)
                    .text_color(p.deleted),
            )
            .title(title.clone())
            .description(description.clone())
            .child(
                h_flex()
                    .mx_4()
                    .mb_2()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_start()
                    .rounded(px(RADIUS_MD))
                    .bg(p.deleted_bg)
                    .border_1()
                    .border_color(with_alpha(p.deleted, 0.40))
                    .child(
                        icons::icon(semantic::ALERT_TRIANGLE)
                            .with_size(Size::XSmall)
                            .text_color(p.deleted)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(FONT_SIZE_XS))
                            .text_color(p.deleted)
                            .child(warning_banner),
                    ),
            )
            .confirm()
            .show_cancel(true)
            .cancel_text("取消")
            .ok_text("确认删除储藏")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_ev, _window, cx| {
                state_ok.update(cx, |s, cx| s.stash_drop(stash_index, cx));
                true
            })
    });
}

// ============================================================================
// SidebarView 主视图实体
// ============================================================================

/// 侧边栏全 CRUD 视图
pub struct SidebarView {
    state: Entity<GitAppState>,

    // 统一微过滤
    filter_input: Entity<InputState>,
    filter_keyword: String,

    // 四大手风琴分组展开态（默认全部展开）
    local_expanded: bool,
    remote_expanded: bool,
    tags_expanded: bool,
    stashes_expanded: bool,

    // 分支目录折叠集合与储藏展开集合
    collapsed_branch_dirs: HashSet<String>,
    expanded_stashes: HashSet<usize>,

    // 悬浮行追踪（避免隐形悬浮按钮拦截点击与造成布局抖动）
    hovered_branch_id: Option<String>,
    hovered_tag_name: Option<String>,
    hovered_stash_ref: Option<String>,

    // 新建分支内联表单（持久化 InputState）
    new_branch_open: bool,
    new_branch_input: Entity<InputState>,
    new_branch_start_point: Option<String>,
    new_branch_checkout: bool,

    // 内联重命名分支（持久化 InputState）
    renaming_branch: Option<String>,
    rename_input: Entity<InputState>,

    // 新建标签内联表单（持久化 InputState）
    new_tag_open: bool,
    new_tag_name_input: Entity<InputState>,
    new_tag_msg_input: Entity<InputState>,

    // 新建储藏内联表单（持久化 InputState）
    new_stash_open: bool,
    new_stash_msg_input: Entity<InputState>,
    new_stash_include_untracked: bool,

    // 订阅句柄（随视图生命周期自动释放）
    _subscriptions: Vec<Subscription>,
}

impl SidebarView {
    /// 创建侧边栏视图并持久化初始化全部 `InputState` 与订阅关系
    pub fn new(
        state: Entity<GitAppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("过滤分支、标签、储藏…")
                .clean_on_escape()
        });
        let new_branch_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("分支名（如 feature/xxx）"));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("新分支名"));
        let new_tag_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("标签名（如 v1.0.0）"));
        let new_tag_msg_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("附注说明（留空则创建轻量标签）")
        });
        let new_stash_msg_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("储藏说明（可选）…"));

        let mut subscriptions = Vec::new();

        // 订阅全局仓库状态变更
        subscriptions.push(cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        }));

        // 过滤框实时同步
        subscriptions.push(cx.subscribe(&filter_input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_keyword = input.read(cx).value().to_string();
                cx.notify();
            }
        }));

        // 新建分支输入：变更刷新禁用态，回车直接提交
        subscriptions.push(
            cx.subscribe_in(&new_branch_input, window, |this, _input, event, window, cx| {
                match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.submit_create_branch(window, cx),
                    _ => {}
                }
            }),
        );

        // 重命名分支输入：回车直接提交
        subscriptions.push(
            cx.subscribe_in(&rename_input, window, |this, _input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_rename_branch(window, cx);
                }
            }),
        );

        // 新建标签名称与说明：变更刷新禁用态，回车提交
        subscriptions.push(
            cx.subscribe_in(&new_tag_name_input, window, |this, _input, event, window, cx| {
                match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.submit_create_tag(window, cx),
                    _ => {}
                }
            }),
        );
        subscriptions.push(
            cx.subscribe_in(&new_tag_msg_input, window, |this, _input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_create_tag(window, cx);
                }
            }),
        );

        // 新建储藏说明：回车直接提交
        subscriptions.push(
            cx.subscribe_in(&new_stash_msg_input, window, |this, _input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_create_stash(window, cx);
                }
            }),
        );

        Self {
            state,
            filter_input,
            filter_keyword: String::new(),
            local_expanded: true,
            remote_expanded: true,
            tags_expanded: true,
            stashes_expanded: true,
            collapsed_branch_dirs: HashSet::new(),
            expanded_stashes: HashSet::new(),
            hovered_branch_id: None,
            hovered_tag_name: None,
            hovered_stash_ref: None,
            new_branch_open: false,
            new_branch_input,
            new_branch_start_point: None,
            new_branch_checkout: true,
            renaming_branch: None,
            rename_input,
            new_tag_open: false,
            new_tag_name_input,
            new_tag_msg_input,
            new_stash_open: false,
            new_stash_msg_input,
            new_stash_include_untracked: true,
            _subscriptions: subscriptions,
        }
    }

    // ------------------------------------------------------------------------
    // 状态与表单控制动作
    // ------------------------------------------------------------------------

    fn toggle_branch_dir(&mut self, dir_id: String, cx: &mut Context<Self>) {
        if !self.collapsed_branch_dirs.remove(&dir_id) {
            self.collapsed_branch_dirs.insert(dir_id);
        }
        cx.notify();
    }

    fn toggle_stash_files(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.expanded_stashes.contains(&index) {
            self.expanded_stashes.remove(&index);
        } else {
            self.expanded_stashes.insert(index);
            let need_load = !self.state.read(cx).stash_files_map.contains_key(&index);
            if need_load {
                self.state.update(cx, |s, cx| s.load_stash_files(index, cx));
            }
        }
        cx.notify();
    }

    fn open_new_branch_form(
        &mut self,
        start_point: Option<String>,
        initial_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.local_expanded = true;
        self.new_branch_start_point = start_point;
        self.new_branch_open = true;
        self.new_branch_input.update(cx, |s, cx| {
            s.set_value(initial_name, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn close_new_branch_form(&mut self, cx: &mut Context<Self>) {
        self.new_branch_open = false;
        self.new_branch_start_point = None;
        cx.notify();
    }

    fn submit_create_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_branch_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let start_point = self.new_branch_start_point.take();
        let checkout = self.new_branch_checkout;
        self.new_branch_open = false;
        self.new_branch_input
            .update(cx, |s, cx| s.set_value("", window, cx));

        self.state.update(cx, |s, cx| {
            if let Some(sp) = start_point {
                s.create_branch_at(name, sp, checkout, cx);
            } else {
                s.create_branch(name, checkout, None, cx);
            }
        });
        cx.notify();
    }

    fn start_rename_branch(
        &mut self,
        branch_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.renaming_branch = Some(branch_name.clone());
        self.rename_input.update(cx, |s, cx| {
            s.set_value(branch_name, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_rename_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming_branch = None;
        self.rename_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn submit_rename_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old_name) = self.renaming_branch.take() else {
            return;
        };
        let next_name = self.rename_input.read(cx).value().trim().to_string();
        self.rename_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        if !next_name.is_empty() && next_name != old_name {
            self.state
                .update(cx, |s, cx| s.rename_branch(old_name, next_name, cx));
        }
        cx.notify();
    }

    fn submit_create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_tag_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let msg_raw = self.new_tag_msg_input.read(cx).value().trim().to_string();
        let message = (!msg_raw.is_empty()).then_some(msg_raw);
        self.new_tag_open = false;
        self.new_tag_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.new_tag_msg_input
            .update(cx, |s, cx| s.set_value("", window, cx));

        self.state
            .update(cx, |s, cx| s.create_tag(name, None, message, cx));
        cx.notify();
    }

    fn submit_create_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg_raw = self.new_stash_msg_input.read(cx).value().trim().to_string();
        let message = (!msg_raw.is_empty()).then_some(msg_raw);
        let include_untracked = self.new_stash_include_untracked;
        self.new_stash_open = false;
        self.new_stash_msg_input
            .update(cx, |s, cx| s.set_value("", window, cx));

        self.state
            .update(cx, |s, cx| s.stash_save(message, include_untracked, cx));
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // 分区渲染辅助
    // ------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn render_section_header(
        &self,
        id: &'static str,
        expanded: bool,
        icon_name: IconName,
        icon_color: Hsla,
        title: &'static str,
        count: usize,
        p: &GitPalette,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        action_button: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .px_2()
            .py_1()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .id(ElementId::Name(id.into()))
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .text_color(p.muted)
                    .hover(|s| s.text_color(p.text))
                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                        on_toggle(this, cx);
                    }))
                    .child(
                        icons::icon(if expanded {
                            semantic::CHEVRON_DOWN
                        } else {
                            semantic::CHEVRON_RIGHT
                        })
                        .with_size(Size::XSmall)
                        .text_color(p.muted)
                        .flex_shrink_0(),
                    )
                    .child(
                        icons::icon(icon_name)
                            .with_size(Size::XSmall)
                            .text_color(icon_color)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .ml_0p5()
                            .text_size(px(FONT_SIZE_MICRO))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(p.faint)
                            .flex_shrink_0()
                            .child(count.to_string()),
                    ),
            )
            .when_some(action_button, |row, btn| row.child(btn))
            .into_any_element()
    }

    fn render_mini_icon_btn(
        id: SharedString,
        icon_name: IconName,
        base_color: Hsla,
        hover_fg: Hsla,
        hover_bg: Hsla,
        tooltip_text: String,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .p_0p5()
            .rounded(px(RADIUS_SM))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(base_color)
            .hover(move |s| s.text_color(hover_fg).bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_ev, _window, cx| {
                cx.stop_propagation();
            })
            .on_click(move |_ev, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .child(icons::icon(icon_name).with_size(Size::XSmall))
            .into_any_element()
    }

    fn render_branch_nodes(
        &self,
        nodes: &[BranchTreeNode],
        force_expanded: bool,
        current_branch_label: &str,
        mono_font: SharedString,
        p: GitPalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let view_entity = cx.entity();

        for node in nodes {
            let padding_left = TREE_BASE_INDENT + (node.depth() as f32) * TREE_INDENT_STEP;

            match node {
                BranchTreeNode::Dir(dir) => {
                    let is_collapsed =
                        !force_expanded && self.collapsed_branch_dirs.contains(&dir.id);
                    let dir_id = dir.id.clone();
                    let tooltip_text =
                        format!("{}/（{} 个分支）", dir.full_path, dir.branch_count);

                    out.push(
                        h_flex()
                            .id(SharedString::from(format!("sb-{}", dir.id)))
                            .h(px(SIDEBAR_ROW_HEIGHT))
                            .pl(px(padding_left))
                            .pr_2()
                            .gap_1()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(FONT_SIZE_SM))
                            .text_color(p.muted)
                            .hover(|s| s.text_color(p.text).bg(p.hover))
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_text.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _ev, _window, cx| {
                                this.toggle_branch_dir(dir_id.clone(), cx);
                            }))
                            .child(
                                icons::icon(if is_collapsed {
                                    semantic::CHEVRON_RIGHT
                                } else {
                                    semantic::CHEVRON_DOWN
                                })
                                .with_size(Size::XSmall)
                                .text_color(p.faint)
                                .flex_shrink_0(),
                            )
                            .child(
                                icons::icon(if is_collapsed {
                                    semantic::FOLDER
                                } else {
                                    semantic::FOLDER_OPEN
                                })
                                .with_size(Size::XSmall)
                                .text_color(if is_collapsed {
                                    p.muted
                                } else {
                                    with_alpha(p.accent, 0.80)
                                })
                                .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_color(with_alpha(p.text, 0.90))
                                    .child(dir.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(FONT_SIZE_XS))
                                    .font_family(mono_font.clone())
                                    .text_color(p.faint)
                                    .child(dir.branch_count.to_string()),
                            )
                            .into_any_element(),
                    );

                    if !is_collapsed {
                        out.extend(self.render_branch_nodes(
                            &dir.children,
                            force_expanded,
                            current_branch_label,
                            mono_font.clone(),
                            p,
                            cx,
                        ));
                    }
                }
                BranchTreeNode::Branch(leaf) => {
                    // 内联重命名模式
                    if !leaf.is_remote
                        && self.renaming_branch.as_deref() == Some(leaf.full_name.as_str())
                    {
                        let view_esc = view_entity.clone();
                        let rename_state = self.rename_input.clone();
                        out.push(
                            h_flex()
                                .id(SharedString::from(format!("sb-rename-{}", leaf.full_name)))
                                .pl(px(padding_left + 14.0))
                                .pr_2()
                                .py_0p5()
                                .gap_1()
                                .items_center()
                                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                                    if ev.keystroke.key == "escape" {
                                        view_esc.update(cx, |this, cx| {
                                            this.cancel_rename_branch(window, cx);
                                        });
                                    }
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&rename_state).xsmall()),
                                )
                                .child({
                                    let view_ok = view_entity.clone();
                                    Self::render_mini_icon_btn(
                                        SharedString::from(format!(
                                            "sb-rename-ok-{}",
                                            leaf.full_name
                                        )),
                                        semantic::CHECK,
                                        gpui::rgb(0xFFFFFF).into(),
                                        gpui::rgb(0xFFFFFF).into(),
                                        with_alpha(p.accent_em, 0.90),
                                        "保存重命名".to_string(),
                                        move |window, cx| {
                                            view_ok.update(cx, |this, cx| {
                                                this.submit_rename_branch(window, cx);
                                            });
                                        },
                                    )
                                })
                                .child({
                                    let view_cancel = view_entity.clone();
                                    Self::render_mini_icon_btn(
                                        SharedString::from(format!(
                                            "sb-rename-cancel-{}",
                                            leaf.full_name
                                        )),
                                        semantic::CLOSE,
                                        p.muted,
                                        p.text,
                                        p.hover,
                                        "取消".to_string(),
                                        move |window, cx| {
                                            view_cancel.update(cx, |this, cx| {
                                                this.cancel_rename_branch(window, cx);
                                            });
                                        },
                                    )
                                })
                                .into_any_element(),
                        );
                        continue;
                    }

                    let ahead = leaf.meta.as_ref().map(|m| m.ahead).unwrap_or(0);
                    let behind = leaf.meta.as_ref().map(|m| m.behind).unwrap_or(0);
                    let is_hovered =
                        self.hovered_branch_id.as_deref() == Some(leaf.id.as_str());
                    let extra_indent = if leaf.depth > 0 { 14.0 } else { 4.0 };
                    let row_pl = padding_left + extra_indent;

                    let tooltip_text = if leaf.is_current {
                        let up = leaf
                            .meta
                            .as_ref()
                            .and_then(|m| m.upstream.as_deref())
                            .map(|u| format!(" → {u}"))
                            .unwrap_or_default();
                        format!("当前分支：{}{}", leaf.full_name, up)
                    } else if leaf.is_remote {
                        format!("点击检出远端分支至本地：{}", leaf.full_name)
                    } else {
                        format!("点击切换至分支：{}（右键更多操作）", leaf.full_name)
                    };

                    let branch_id_hover = leaf.id.clone();
                    let full_name_click = leaf.full_name.clone();
                    let is_current = leaf.is_current;
                    let is_remote = leaf.is_remote;
                    let state_click = self.state.clone();

                    // 右键菜单闭包捕获
                    let menu_state = self.state.clone();
                    let menu_view = view_entity.clone();
                    let menu_branch = leaf.full_name.clone();
                    let menu_current_label = current_branch_label.to_string();

                    // 悬浮快捷按钮（合并 / 删除）
                    let hover_actions = if !is_current && !is_remote && is_hovered {
                        let state_merge = self.state.clone();
                        let bn_merge = leaf.full_name.clone();
                        let state_del = self.state.clone();
                        let bn_del = leaf.full_name.clone();
                        Some(
                            h_flex()
                                .items_center()
                                .gap_0p5()
                                .child(Self::render_mini_icon_btn(
                                    SharedString::from(format!("sb-merge-{}", leaf.full_name)),
                                    semantic::GIT_MERGE,
                                    p.faint,
                                    p.accent,
                                    p.active,
                                    format!("合并 {} 到当前分支", leaf.full_name),
                                    move |_window, cx| {
                                        let target = bn_merge.clone();
                                        state_merge.update(cx, |s, cx| {
                                            s.merge_branch(target, false, cx);
                                        });
                                    },
                                ))
                                .child(Self::render_mini_icon_btn(
                                    SharedString::from(format!("sb-del-{}", leaf.full_name)),
                                    semantic::TRASH,
                                    p.faint,
                                    p.deleted,
                                    p.deleted_bg,
                                    format!("删除分支：{}", leaf.full_name),
                                    move |window, cx| {
                                        open_delete_branch_dialog(
                                            state_del.clone(),
                                            bn_del.clone(),
                                            p,
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                                .into_any_element(),
                        )
                    } else if is_remote && is_hovered {
                        Some(
                            div()
                                .text_size(px(FONT_SIZE_MICRO))
                                .text_color(p.faint)
                                .child("检出")
                                .into_any_element(),
                        )
                    } else {
                        None
                    };

                    let row = h_flex()
                        .id(SharedString::from(format!("sb-{}", leaf.id)))
                        .relative()
                        .h(px(SIDEBAR_ROW_HEIGHT))
                        .pl(px(row_pl))
                        .pr_2()
                        .items_center()
                        .justify_between()
                        .text_size(px(FONT_SIZE_SM))
                        .when(is_current, |d| {
                            d.bg(p.select)
                                .text_color(p.text)
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_default()
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top_0()
                                        .bottom_0()
                                        .w(px(2.0))
                                        .bg(p.accent_em),
                                )
                        })
                        .when(!is_current, |d| {
                            d.text_color(p.muted)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).text_color(p.text))
                                .on_click(move |_ev, _window, cx| {
                                    let target = full_name_click.clone();
                                    state_click.update(cx, |s, cx| {
                                        s.checkout_branch(target, cx);
                                    });
                                })
                        })
                        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                            if *hovered {
                                if this.hovered_branch_id.as_deref()
                                    != Some(branch_id_hover.as_str())
                                {
                                    this.hovered_branch_id = Some(branch_id_hover.clone());
                                    cx.notify();
                                }
                            } else if this.hovered_branch_id.as_deref()
                                == Some(branch_id_hover.as_str())
                            {
                                this.hovered_branch_id = None;
                                cx.notify();
                            }
                        }))
                        .tooltip(move |window, cx| {
                            Tooltip::new(tooltip_text.clone()).build(window, cx)
                        })
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .mr_1()
                                .gap_1p5()
                                .items_center()
                                .child(if is_current {
                                    div()
                                        .w(px(8.0))
                                        .h(px(8.0))
                                        .mx_0p5()
                                        .rounded(px(RADIUS_FULL))
                                        .bg(p.accent)
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else if is_remote {
                                    icons::icon(semantic::GLOBE)
                                        .with_size(Size::XSmall)
                                        .text_color(with_alpha(p.renamed, 0.80))
                                        .flex_shrink_0()
                                        .into_any_element()
                                } else {
                                    icons::icon(semantic::GIT_BRANCH)
                                        .with_size(Size::XSmall)
                                        .text_color(if is_hovered { p.muted } else { p.faint })
                                        .flex_shrink_0()
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .child(leaf.short_name.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .when(ahead > 0, |r| {
                                    r.child(
                                        div()
                                            .px_1()
                                            .rounded(px(RADIUS_SM))
                                            .bg(p.added_bg)
                                            .text_color(p.added)
                                            .text_size(px(FONT_SIZE_MICRO))
                                            .font_family(mono_font.clone())
                                            .child(format!("↑{ahead}")),
                                    )
                                })
                                .when(behind > 0, |r| {
                                    r.child(
                                        div()
                                            .px_1()
                                            .rounded(px(RADIUS_SM))
                                            .bg(p.modified_bg)
                                            .text_color(p.modified)
                                            .text_size(px(FONT_SIZE_MICRO))
                                            .font_family(mono_font.clone())
                                            .child(format!("↓{behind}")),
                                    )
                                })
                                .when(is_current, |r| {
                                    r.child(
                                        div()
                                            .px_1()
                                            .rounded(px(RADIUS_SM))
                                            .bg(with_alpha(p.accent_em, 0.20))
                                            .text_color(p.accent)
                                            .text_size(px(FONT_SIZE_MICRO))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("HEAD"),
                                    )
                                })
                                .when_some(hover_actions, |r, actions| r.child(actions)),
                        )
                        .context_menu(move |menu: PopupMenu, _window, _cx| {
                            let s = menu_state.clone();
                            let v = menu_view.clone();
                            let bn = menu_branch.clone();
                            let cur_label = menu_current_label.clone();

                            if !is_remote {
                                let s_checkout = s.clone();
                                let bn_checkout = bn.clone();
                                let s_merge = s.clone();
                                let bn_merge = bn.clone();
                                let v_new = v.clone();
                                let bn_new = bn.clone();
                                let v_rename = v.clone();
                                let bn_rename = bn.clone();
                                let s_copy = s.clone();
                                let bn_copy = bn.clone();
                                let s_del = s.clone();
                                let bn_del = bn.clone();

                                menu.min_w(px(208.0))
                                    .item(
                                        PopupMenuItem::new("切换到此分支")
                                            .icon(semantic::ARROW_RIGHT)
                                            .disabled(is_current)
                                            .on_click(move |_ev, _window, cx| {
                                                let target = bn_checkout.clone();
                                                s_checkout.update(cx, |st, cx| {
                                                    st.checkout_branch(target, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(format!(
                                            "合并到当前分支 ({cur_label})"
                                        ))
                                        .icon(semantic::GIT_MERGE)
                                        .disabled(is_current)
                                        .on_click(move |_ev, _window, cx| {
                                            let target = bn_merge.clone();
                                            s_merge.update(cx, |st, cx| {
                                                st.merge_branch(target, false, cx);
                                            });
                                        }),
                                    )
                                    .item(
                                        PopupMenuItem::new("从此分支新建分支…")
                                            .icon(semantic::PLUS)
                                            .on_click(move |_ev, window, cx| {
                                                let sp = bn_new.clone();
                                                v_new.update(cx, |this, cx| {
                                                    this.open_new_branch_form(
                                                        Some(sp),
                                                        String::new(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new("重命名分支…")
                                            .icon(semantic::EDIT)
                                            .on_click(move |_ev, window, cx| {
                                                let old = bn_rename.clone();
                                                v_rename.update(cx, |this, cx| {
                                                    this.start_rename_branch(old, window, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new("复制分支名称")
                                            .icon(semantic::COPY)
                                            .on_click(move |_ev, _window, cx| {
                                                copy_with_notice(
                                                    &s_copy,
                                                    bn_copy.clone(),
                                                    "分支名",
                                                    cx,
                                                );
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new("删除分支…")
                                            .icon(semantic::TRASH)
                                            .danger()
                                            .disabled(is_current)
                                            .on_click(move |_ev, window, cx| {
                                                open_delete_branch_dialog(
                                                    s_del.clone(),
                                                    bn_del.clone(),
                                                    p,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                            } else {
                                let s_checkout = s.clone();
                                let bn_checkout = bn.clone();
                                let s_merge = s.clone();
                                let bn_merge = bn.clone();
                                let s_copy = s.clone();
                                let bn_copy = bn.clone();

                                menu.min_w(px(208.0))
                                    .item(
                                        PopupMenuItem::new("检出为本地跟踪分支")
                                            .icon(semantic::ARROW_RIGHT)
                                            .on_click(move |_ev, _window, cx| {
                                                let target = bn_checkout.clone();
                                                s_checkout.update(cx, |st, cx| {
                                                    st.checkout_branch(target, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(format!(
                                            "合并到当前分支 ({cur_label})"
                                        ))
                                        .icon(semantic::GIT_MERGE)
                                        .on_click(move |_ev, _window, cx| {
                                            let target = bn_merge.clone();
                                            s_merge.update(cx, |st, cx| {
                                                st.merge_branch(target, false, cx);
                                            });
                                        }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new("复制远端分支名")
                                            .icon(semantic::COPY)
                                            .on_click(move |_ev, _window, cx| {
                                                copy_with_notice(
                                                    &s_copy,
                                                    bn_copy.clone(),
                                                    "远端分支名",
                                                    cx,
                                                );
                                            }),
                                    )
                            }
                        });

                    out.push(row.into_any_element());
                }
            }
        }

        out
    }

    fn render_new_branch_form(
        &self,
        p: GitPalette,
        mono_font: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_submit = !self.new_branch_input.read(cx).value().trim().is_empty();
        let start_point = self.new_branch_start_point.clone();

        v_flex()
            .id("sb-new-branch-form")
            .mx_2()
            .mb_1p5()
            .p_2()
            .gap_1p5()
            .rounded(px(RADIUS_MD))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.key == "escape" {
                    this.close_new_branch_form(cx);
                }
            }))
            .when_some(start_point, |box_el, sp| {
                box_el.child(
                    h_flex()
                        .text_size(px(FONT_SIZE_XS))
                        .font_family(mono_font.clone())
                        .text_color(p.muted)
                        .child("基于：")
                        .child(div().truncate().text_color(p.accent).child(sp)),
                )
            })
            .child(Input::new(&self.new_branch_input).xsmall())
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Checkbox::new("sb-new-branch-checkout")
                            .xsmall()
                            .checked(self.new_branch_checkout)
                            .label("创建后切换")
                            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                                this.new_branch_checkout = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("sb-new-branch-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.close_new_branch_form(cx);
                                    })),
                            )
                            .child(
                                Button::new("sb-new-branch-submit")
                                    .info()
                                    .xsmall()
                                    .label("创建")
                                    .disabled(!can_submit)
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.submit_create_branch(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_new_tag_form(&self, p: GitPalette, cx: &mut Context<Self>) -> AnyElement {
        let can_submit = !self.new_tag_name_input.read(cx).value().trim().is_empty();

        v_flex()
            .id("sb-new-tag-form")
            .mx_2()
            .mb_1p5()
            .p_2()
            .gap_1p5()
            .rounded(px(RADIUS_MD))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.key == "escape" {
                    this.new_tag_open = false;
                    cx.notify();
                }
            }))
            .child(Input::new(&self.new_tag_name_input).xsmall())
            .child(Input::new(&self.new_tag_msg_input).xsmall())
            .child(
                h_flex()
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new("sb-new-tag-cancel")
                            .ghost()
                            .xsmall()
                            .label("取消")
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.new_tag_open = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("sb-new-tag-submit")
                            .info()
                            .xsmall()
                            .label("创建标签")
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _ev, window, cx| {
                                this.submit_create_tag(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_new_stash_form(&self, p: GitPalette, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .id("sb-new-stash-form")
            .mx_2()
            .mb_1p5()
            .p_2()
            .gap_1p5()
            .rounded(px(RADIUS_MD))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.key == "escape" {
                    this.new_stash_open = false;
                    cx.notify();
                }
            }))
            .child(Input::new(&self.new_stash_msg_input).xsmall())
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Checkbox::new("sb-new-stash-untracked")
                            .xsmall()
                            .checked(self.new_stash_include_untracked)
                            .label("含未跟踪文件")
                            .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                                this.new_stash_include_untracked = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("sb-new-stash-cancel")
                                    .ghost()
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.new_stash_open = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("sb-new-stash-submit")
                                    .info()
                                    .xsmall()
                                    .label("储藏")
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.submit_create_stash(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_tag_rows(
        &self,
        tags: &[TagItem],
        mono_font: SharedString,
        p: GitPalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let view_entity = cx.entity();
        tags.iter()
            .map(|tag| {
                let is_hovered = self.hovered_tag_name.as_deref() == Some(tag.name.as_str());
                let sha_short = short_sha(&tag.target_sha);
                let tooltip_text = match (tag.is_annotated, tag.message.as_deref()) {
                    (true, Some(msg)) if !msg.is_empty() => {
                        format!("[附注标签] {} ({sha_short})\n{msg}", tag.name)
                    }
                    (true, _) => format!("[附注标签] {} ({sha_short})", tag.name),
                    (false, _) => format!("[轻量标签] {} ({sha_short})", tag.name),
                };

                let hover_name = tag.name.clone();
                let menu_state = self.state.clone();
                let menu_view = view_entity.clone();
                let menu_tag = tag.clone();

                let right_slot = if is_hovered {
                    let state_del = self.state.clone();
                    let name_del = tag.name.clone();
                    Self::render_mini_icon_btn(
                        SharedString::from(format!("sb-del-tag-{}", tag.name)),
                        semantic::TRASH,
                        p.faint,
                        p.deleted,
                        p.deleted_bg,
                        format!("删除标签 {}", tag.name),
                        move |window, cx| {
                            open_delete_tag_dialog(state_del.clone(), name_del.clone(), window, cx);
                        },
                    )
                } else {
                    div()
                        .text_size(px(FONT_SIZE_MICRO))
                        .font_family(mono_font.clone())
                        .text_color(p.faint)
                        .child(sha_short)
                        .into_any_element()
                };

                h_flex()
                    .id(SharedString::from(format!("sb-tag:{}", tag.name)))
                    .h(px(SIDEBAR_ROW_HEIGHT))
                    .pl_4()
                    .pr_2()
                    .items_center()
                    .justify_between()
                    .text_size(px(FONT_SIZE_SM))
                    .text_color(p.muted)
                    .hover(|s| s.bg(p.hover).text_color(p.text))
                    .tooltip(move |window, cx| {
                        Tooltip::new(tooltip_text.clone()).build(window, cx)
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                        if *hovered {
                            if this.hovered_tag_name.as_deref() != Some(hover_name.as_str()) {
                                this.hovered_tag_name = Some(hover_name.clone());
                                cx.notify();
                            }
                        } else if this.hovered_tag_name.as_deref() == Some(hover_name.as_str()) {
                            this.hovered_tag_name = None;
                            cx.notify();
                        }
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .mr_1()
                            .gap_1p5()
                            .items_center()
                            .child(
                                icons::icon(semantic::TAG)
                                    .with_size(Size::XSmall)
                                    .text_color(if tag.is_annotated {
                                        p.modified
                                    } else {
                                        p.faint
                                    })
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_color(with_alpha(p.text, 0.90))
                                    .child(tag.name.clone()),
                            )
                            .when(tag.is_annotated, |r| {
                                r.child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded(px(RADIUS_FULL))
                                        .bg(p.modified)
                                        .flex_shrink_0(),
                                )
                            }),
                    )
                    .child(right_slot)
                    .context_menu(move |menu: PopupMenu, _window, _cx| {
                        let s_checkout = menu_state.clone();
                        let sha_checkout = menu_tag.target_sha.clone();
                        let v_branch = menu_view.clone();
                        let sha_branch = menu_tag.target_sha.clone();
                        let release_name = format!("release/{}", menu_tag.name);
                        let s_copy_name = menu_state.clone();
                        let name_copy = menu_tag.name.clone();
                        let s_copy_sha = menu_state.clone();
                        let sha_copy = menu_tag.target_sha.clone();
                        let s_del = menu_state.clone();
                        let name_del = menu_tag.name.clone();

                        menu.min_w(px(208.0))
                            .item(
                                PopupMenuItem::new("检出标签指向的提交")
                                    .icon(semantic::ARROW_RIGHT)
                                    .on_click(move |_ev, _window, cx| {
                                        let sha = sha_checkout.clone();
                                        s_checkout.update(cx, |st, cx| {
                                            st.checkout_commit(sha, cx);
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("基于此标签创建分支…")
                                    .icon(semantic::PLUS)
                                    .on_click(move |_ev, window, cx| {
                                        let sp = sha_branch.clone();
                                        let init_name = release_name.clone();
                                        v_branch.update(cx, |this, cx| {
                                            this.open_new_branch_form(
                                                Some(sp),
                                                init_name,
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new("复制标签名")
                                    .icon(semantic::COPY)
                                    .on_click(move |_ev, _window, cx| {
                                        copy_with_notice(&s_copy_name, name_copy.clone(), "标签名", cx);
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("复制目标 SHA")
                                    .icon(semantic::COPY)
                                    .on_click(move |_ev, _window, cx| {
                                        copy_with_notice(
                                            &s_copy_sha,
                                            sha_copy.clone(),
                                            "提交 SHA",
                                            cx,
                                        );
                                    }),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new("删除标签…")
                                    .icon(semantic::TRASH)
                                    .danger()
                                    .on_click(move |_ev, window, cx| {
                                        open_delete_tag_dialog(
                                            s_del.clone(),
                                            name_del.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn render_stash_rows(
        &self,
        stashes: &[StashEntry],
        stash_files_map: &HashMap<usize, Vec<CommitChangedFile>>,
        stash_files_loading: &HashSet<usize>,
        mono_font: SharedString,
        p: GitPalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now_secs = now_unix_secs();
        let view_entity = cx.entity();

        stashes
            .iter()
            .map(|entry| {
                let is_expanded = self.expanded_stashes.contains(&entry.index);
                let is_hovered =
                    self.hovered_stash_ref.as_deref() == Some(entry.ref_name.as_str());
                let is_loading = stash_files_loading.contains(&entry.index);
                let files = stash_files_map.get(&entry.index);
                let tooltip_text = format!(
                    "{} ({})\n{}\n点击展开变更文件，右键更多操作",
                    entry.ref_name, entry.branch, entry.message
                );

                let idx_click = entry.index;
                let ref_hover = entry.ref_name.clone();
                let menu_state = self.state.clone();
                let menu_view = view_entity.clone();
                let menu_entry = entry.clone();

                let hover_actions = if is_hovered {
                    let s_apply = self.state.clone();
                    let s_pop = self.state.clone();
                    let s_drop = self.state.clone();
                    let drop_entry = entry.clone();
                    let idx_a = entry.index;
                    let idx_p = entry.index;

                    Some(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .child(Self::render_mini_icon_btn(
                                SharedString::from(format!("sb-stash-apply-{}", entry.ref_name)),
                                semantic::PLAY,
                                p.muted,
                                p.added,
                                p.active,
                                "应用储藏 (Apply)".to_string(),
                                move |_window, cx| {
                                    s_apply.update(cx, |s, cx| s.stash_apply(idx_a, cx));
                                },
                            ))
                            .child(Self::render_mini_icon_btn(
                                SharedString::from(format!("sb-stash-pop-{}", entry.ref_name)),
                                semantic::UPLOAD,
                                p.muted,
                                p.accent,
                                p.active,
                                "弹出储藏 (Pop)".to_string(),
                                move |_window, cx| {
                                    s_pop.update(cx, |s, cx| s.stash_pop(Some(idx_p), cx));
                                },
                            ))
                            .child(Self::render_mini_icon_btn(
                                SharedString::from(format!("sb-stash-drop-{}", entry.ref_name)),
                                semantic::TRASH,
                                p.muted,
                                p.deleted,
                                p.deleted_bg,
                                "丢弃储藏 (Drop)".to_string(),
                                move |window, cx| {
                                    open_drop_stash_dialog(
                                        s_drop.clone(),
                                        drop_entry.clone(),
                                        p,
                                        window,
                                        cx,
                                    );
                                },
                            ))
                            .into_any_element(),
                    )
                } else {
                    None
                };

                let expanded_files_el = is_expanded.then(|| {
                    let mut container = v_flex()
                        .pl_6()
                        .pr_2()
                        .pb_1p5()
                        .gap_0p5()
                        .bg(with_alpha(p.bg, 0.40))
                        .border_t_1()
                        .border_b_1()
                        .border_color(with_alpha(p.border_muted, 0.60));

                    if is_loading || files.is_none() {
                        container = container.child(
                            div()
                                .py_1()
                                .text_size(px(FONT_SIZE_XS))
                                .text_color(p.faint)
                                .child("正在加载文件…"),
                        );
                    } else if let Some(list) = files {
                        if list.is_empty() {
                            container = container.child(
                                div()
                                    .py_1()
                                    .text_size(px(FONT_SIZE_XS))
                                    .text_color(p.faint)
                                    .child("无变更文件记录"),
                            );
                        } else {
                            for f in list {
                                let (badge, badge_color) = file_status_badge(f.status, &p);
                                let f_path = f.path.clone();
                                container = container.child(
                                    h_flex()
                                        .id(SharedString::from(format!(
                                            "sb-stash-{}-file-{}",
                                            entry.index, f.path
                                        )))
                                        .py_0p5()
                                        .gap_1p5()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(FONT_SIZE_XS))
                                        .font_family(mono_font.clone())
                                        .text_color(p.muted)
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(f_path.clone()).build(window, cx)
                                        })
                                        .child(
                                            div()
                                                .w(px(12.0))
                                                .flex_shrink_0()
                                                .text_size(px(FONT_SIZE_MICRO))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(badge_color)
                                                .child(badge),
                                        )
                                        .child(div().flex_1().min_w_0().truncate().child(f.path.clone()))
                                        .child(
                                            h_flex()
                                                .flex_shrink_0()
                                                .items_center()
                                                .gap_1()
                                                .when(f.additions > 0, |r| {
                                                    r.child(
                                                        div()
                                                            .text_color(p.added)
                                                            .child(format!("+{}", f.additions)),
                                                    )
                                                })
                                                .when(f.deletions > 0, |r| {
                                                    r.child(
                                                        div()
                                                            .text_color(p.deleted)
                                                            .child(format!("-{}", f.deletions)),
                                                    )
                                                }),
                                        ),
                                );
                            }
                        }
                    }
                    container
                });

                v_flex()
                    .child(
                        v_flex()
                            .id(SharedString::from(format!("sb-stash:{}", entry.ref_name)))
                            .px_2p5()
                            .py_1p5()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_text.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _ev, _window, cx| {
                                this.toggle_stash_files(idx_click, cx);
                            }))
                            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                                if *hovered {
                                    if this.hovered_stash_ref.as_deref()
                                        != Some(ref_hover.as_str())
                                    {
                                        this.hovered_stash_ref = Some(ref_hover.clone());
                                        cx.notify();
                                    }
                                } else if this.hovered_stash_ref.as_deref()
                                    == Some(ref_hover.as_str())
                                {
                                    this.hovered_stash_ref = None;
                                    cx.notify();
                                }
                            }))
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .min_w_0()
                                            .flex_1()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                icons::icon(if is_expanded {
                                                    semantic::CHEVRON_DOWN
                                                } else {
                                                    semantic::CHEVRON_RIGHT
                                                })
                                                .with_size(Size::XSmall)
                                                .text_color(p.faint)
                                                .flex_shrink_0(),
                                            )
                                            .child(
                                                div()
                                                    .px_1()
                                                    .rounded(px(RADIUS_SM))
                                                    .bg(p.elevated)
                                                    .text_color(p.accent)
                                                    .text_size(px(FONT_SIZE_MICRO))
                                                    .font_family(mono_font.clone())
                                                    .flex_shrink_0()
                                                    .child(entry.ref_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(FONT_SIZE_MICRO))
                                                    .font_family(mono_font.clone())
                                                    .text_color(p.faint)
                                                    .child(entry.branch.clone()),
                                            ),
                                    )
                                    .when_some(hover_actions, |r, actions| r.child(actions)),
                            )
                            .child(
                                h_flex()
                                    .pl_4()
                                    .mt_0p5()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(with_alpha(p.text, 0.90))
                                            .child(entry.message.clone()),
                                    )
                                    .when(entry.timestamp > 0, |r| {
                                        r.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(FONT_SIZE_MICRO))
                                                .text_color(p.faint)
                                                .child(format_relative_time(
                                                    entry.timestamp,
                                                    now_secs,
                                                )),
                                        )
                                    }),
                            )
                            .context_menu(move |menu: PopupMenu, _window, _cx| {
                                let s_apply = menu_state.clone();
                                let s_pop = menu_state.clone();
                                let v_toggle = menu_view.clone();
                                let s_copy = menu_state.clone();
                                let msg_copy = menu_entry.message.clone();
                                let s_drop = menu_state.clone();
                                let drop_entry = menu_entry.clone();
                                let idx = menu_entry.index;
                                let toggle_label = if is_expanded {
                                    "收起变更文件"
                                } else {
                                    "查看变更文件"
                                };

                                menu.min_w(px(220.0))
                                    .item(
                                        PopupMenuItem::new("应用储藏 (Apply，保留条目)")
                                            .icon(semantic::PLAY)
                                            .on_click(move |_ev, _window, cx| {
                                                s_apply.update(cx, |st, cx| {
                                                    st.stash_apply(idx, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new("弹出储藏 (Pop，应用并移除)")
                                            .icon(semantic::UPLOAD)
                                            .on_click(move |_ev, _window, cx| {
                                                s_pop.update(cx, |st, cx| {
                                                    st.stash_pop(Some(idx), cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new(toggle_label)
                                            .icon(semantic::FILE_CODE_ALT)
                                            .on_click(move |_ev, _window, cx| {
                                                v_toggle.update(cx, |this, cx| {
                                                    this.toggle_stash_files(idx, cx);
                                                });
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new("复制储藏说明")
                                            .icon(semantic::COPY)
                                            .on_click(move |_ev, _window, cx| {
                                                copy_with_notice(
                                                    &s_copy,
                                                    msg_copy.clone(),
                                                    "储藏说明",
                                                    cx,
                                                );
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new(format!("丢弃 {}…", menu_entry.ref_name))
                                            .icon(semantic::TRASH)
                                            .danger()
                                            .on_click(move |_ev, window, cx| {
                                                open_drop_stash_dialog(
                                                    s_drop.clone(),
                                                    drop_entry.clone(),
                                                    p,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                            }),
                    )
                    .when_some(expanded_files_el, |wrapper, el| wrapper.child(el))
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for SidebarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let p = theme::palette(state.theme);
        let mono_font = cx.theme().mono_font_family.clone();
        let current_branch = state.current_branch.clone();
        let current_branch_label = current_branch.as_deref().unwrap_or("HEAD").to_string();
        let kw = self.filter_keyword.trim().to_lowercase();
        let force_expanded = !kw.is_empty();

        // 构建本地 / 远端分支目录树
        let local_meta_map: HashMap<&str, &BranchItem> = state
            .branches
            .as_ref()
            .map(|b| {
                b.local_branch_items
                    .iter()
                    .map(|i| (i.name.as_str(), i))
                    .collect()
            })
            .unwrap_or_default();

        let local_tree = state
            .branches
            .as_ref()
            .map(|b| {
                build_branch_tree(
                    &b.local_branches,
                    "local",
                    false,
                    current_branch.as_deref(),
                    Some(&local_meta_map),
                    &self.filter_keyword,
                )
            })
            .unwrap_or_default();
        let remote_tree = state
            .branches
            .as_ref()
            .map(|b| {
                build_branch_tree(
                    &b.remote_branches,
                    "remote",
                    true,
                    current_branch.as_deref(),
                    None,
                    &self.filter_keyword,
                )
            })
            .unwrap_or_default();

        let local_count = count_branch_nodes(&local_tree);
        let remote_count = count_branch_nodes(&remote_tree);

        let filtered_tags: Vec<TagItem> = if kw.is_empty() {
            state.tags.clone()
        } else {
            state
                .tags
                .iter()
                .filter(|t| {
                    t.name.to_lowercase().contains(&kw)
                        || t.message
                            .as_deref()
                            .is_some_and(|m| m.to_lowercase().contains(&kw))
                })
                .cloned()
                .collect()
        };

        let filtered_stashes: Vec<StashEntry> = if kw.is_empty() {
            state.stashes.clone()
        } else {
            state
                .stashes
                .iter()
                .filter(|s| {
                    s.message.to_lowercase().contains(&kw)
                        || s.branch.to_lowercase().contains(&kw)
                        || s.ref_name.to_lowercase().contains(&kw)
                })
                .cloned()
                .collect()
        };

        let total_worktree_changes = state
            .status
            .as_ref()
            .map(|s| s.staged.len() + s.unstaged.len() + s.untracked.len())
            .unwrap_or(0);
        let stash_files_map = state.stash_files_map.clone();
        let stash_files_loading = state.stash_files_loading.clone();

        // 组 1 头部 `+` 按钮
        let local_add_btn = {
            let view = cx.entity();
            Self::render_mini_icon_btn(
                "sb-local-add".into(),
                semantic::PLUS,
                p.muted,
                p.text,
                p.hover,
                "新建本地分支".to_string(),
                move |window, cx| {
                    view.update(cx, |this, cx| {
                        this.local_expanded = true;
                        this.new_branch_start_point = None;
                        let next_open = !this.new_branch_open;
                        this.new_branch_open = next_open;
                        if next_open {
                            this.new_branch_input.update(cx, |s, cx| {
                                s.focus(window, cx);
                            });
                        }
                        cx.notify();
                    });
                },
            )
        };

        // 组 3 头部 `+` 按钮
        let tag_add_btn = {
            let view = cx.entity();
            Self::render_mini_icon_btn(
                "sb-tag-add".into(),
                semantic::PLUS,
                p.muted,
                p.text,
                p.hover,
                "在当前 HEAD 新建标签".to_string(),
                move |window, cx| {
                    view.update(cx, |this, cx| {
                        this.tags_expanded = true;
                        let next_open = !this.new_tag_open;
                        this.new_tag_open = next_open;
                        if next_open {
                            this.new_tag_name_input.update(cx, |s, cx| {
                                s.focus(window, cx);
                            });
                        }
                        cx.notify();
                    });
                },
            )
        };

        // 组 4 头部 `+` 按钮（工作区干净时禁用）
        let stash_add_btn = {
            let view = cx.entity();
            let tooltip_text = if total_worktree_changes > 0 {
                format!("将当前 {total_worktree_changes} 项工作区更改保存到储藏")
            } else {
                "工作区干净，暂无可储藏更改".to_string()
            };
            div()
                .id("sb-stash-add")
                .p_0p5()
                .rounded(px(RADIUS_SM))
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .when(total_worktree_changes == 0, |d| d.opacity(0.35))
                .when(total_worktree_changes > 0, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(p.text).bg(p.hover))
                        .on_click(move |_ev, window, cx| {
                            view.update(cx, |this, cx| {
                                this.stashes_expanded = true;
                                let next_open = !this.new_stash_open;
                                this.new_stash_open = next_open;
                                if next_open {
                                    this.new_stash_msg_input.update(cx, |s, cx| {
                                        s.focus(window, cx);
                                    });
                                }
                                cx.notify();
                            });
                        })
                })
                .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                .child(icons::icon(semantic::PLUS).with_size(Size::XSmall))
                .into_any_element()
        };

        let local_rows = self.local_expanded.then(|| {
            self.render_branch_nodes(
                &local_tree,
                force_expanded,
                &current_branch_label,
                mono_font.clone(),
                p,
                cx,
            )
        });
        let remote_rows = self.remote_expanded.then(|| {
            self.render_branch_nodes(
                &remote_tree,
                force_expanded,
                &current_branch_label,
                mono_font.clone(),
                p,
                cx,
            )
        });
        let tag_rows = self
            .tags_expanded
            .then(|| self.render_tag_rows(&filtered_tags, mono_font.clone(), p, cx));
        let stash_rows = self.stashes_expanded.then(|| {
            self.render_stash_rows(
                &filtered_stashes,
                &stash_files_map,
                &stash_files_loading,
                mono_font.clone(),
                p,
                cx,
            )
        });

        let has_filter_text = !self.filter_keyword.is_empty();
        let clear_filter_btn = has_filter_text.then(|| {
            let input_ref = self.filter_input.clone();
            let view = cx.entity();
            Self::render_mini_icon_btn(
                "sb-filter-clear".into(),
                semantic::CLOSE,
                p.faint,
                p.text,
                p.hover,
                "清空过滤".to_string(),
                move |window, cx| {
                    input_ref.update(cx, |s, cx| s.clean(window, cx));
                    view.update(cx, |this, cx| {
                        this.filter_keyword.clear();
                        cx.notify();
                    });
                },
            )
        });

        v_flex()
            .id("sidebar-view")
            .size_full()
            .bg(p.panel)
            .overflow_hidden()
            // 顶部统一微过滤框
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .border_b_1()
                    .border_color(p.border)
                    .flex_shrink_0()
                    .child(
                        Input::new(&self.filter_input)
                            .xsmall()
                            .prefix(
                                icons::icon(semantic::SEARCH)
                                    .with_size(Size::XSmall)
                                    .text_color(p.faint),
                            )
                            .when_some(clear_filter_btn, |inp, btn| inp.suffix(btn)),
                    ),
            )
            // 四分区手风琴滚动主区
            .child(
                v_flex()
                    .id("sidebar-scroll-body")
                    .flex_1()
                    .min_h_0()
                    .py_1()
                    .gap_1()
                    .overflow_y_scrollbar()
                    // 1. 本地分支树
                    .child(
                        v_flex()
                            .child(self.render_section_header(
                                "sb-sec-local",
                                self.local_expanded,
                                semantic::GIT_BRANCH,
                                with_alpha(p.accent, 0.80),
                                "本地分支",
                                local_count,
                                &p,
                                |this, cx| {
                                    this.local_expanded = !this.local_expanded;
                                    cx.notify();
                                },
                                Some(local_add_btn),
                                cx,
                            ))
                            .when(self.new_branch_open, |sec| {
                                sec.child(self.render_new_branch_form(p, mono_font.clone(), cx))
                            })
                            .when_some(local_rows, |sec, rows| {
                                if rows.is_empty() {
                                    sec.child(
                                        div()
                                            .px_4()
                                            .py_1p5()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.faint)
                                            .child("无匹配的本地分支"),
                                    )
                                } else {
                                    sec.child(v_flex().children(rows))
                                }
                            }),
                    )
                    // 2. 远端分支树
                    .child(
                        v_flex()
                            .pt_1()
                            .border_t_1()
                            .border_color(p.border_muted)
                            .child(self.render_section_header(
                                "sb-sec-remote",
                                self.remote_expanded,
                                semantic::GLOBE,
                                with_alpha(p.renamed, 0.80),
                                "远端分支",
                                remote_count,
                                &p,
                                |this, cx| {
                                    this.remote_expanded = !this.remote_expanded;
                                    cx.notify();
                                },
                                None,
                                cx,
                            ))
                            .when_some(remote_rows, |sec, rows| {
                                if rows.is_empty() {
                                    sec.child(
                                        div()
                                            .px_4()
                                            .py_1p5()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.faint)
                                            .child("无匹配的远端分支"),
                                    )
                                } else {
                                    sec.child(v_flex().children(rows))
                                }
                            }),
                    )
                    // 3. 标签列表
                    .child(
                        v_flex()
                            .pt_1()
                            .border_t_1()
                            .border_color(p.border_muted)
                            .child(self.render_section_header(
                                "sb-sec-tags",
                                self.tags_expanded,
                                semantic::TAG,
                                p.modified,
                                "标签",
                                filtered_tags.len(),
                                &p,
                                |this, cx| {
                                    this.tags_expanded = !this.tags_expanded;
                                    cx.notify();
                                },
                                Some(tag_add_btn),
                                cx,
                            ))
                            .when(self.new_tag_open, |sec| {
                                sec.child(self.render_new_tag_form(p, cx))
                            })
                            .when_some(tag_rows, |sec, rows| {
                                if rows.is_empty() {
                                    sec.child(
                                        div()
                                            .px_4()
                                            .py_1p5()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.faint)
                                            .child("暂无标签"),
                                    )
                                } else {
                                    sec.child(v_flex().children(rows))
                                }
                            }),
                    )
                    // 4. 储藏列表
                    .child(
                        v_flex()
                            .pt_1()
                            .border_t_1()
                            .border_color(p.border_muted)
                            .child(self.render_section_header(
                                "sb-sec-stashes",
                                self.stashes_expanded,
                                semantic::ARCHIVE,
                                with_alpha(p.added, 0.80),
                                "储藏",
                                filtered_stashes.len(),
                                &p,
                                |this, cx| {
                                    this.stashes_expanded = !this.stashes_expanded;
                                    cx.notify();
                                },
                                Some(stash_add_btn),
                                cx,
                            ))
                            .when(self.new_stash_open, |sec| {
                                sec.child(self.render_new_stash_form(p, cx))
                            })
                            .when_some(stash_rows, |sec, rows| {
                                if rows.is_empty() {
                                    sec.child(
                                        div()
                                            .px_4()
                                            .py_1p5()
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.faint)
                                            .child("暂无储藏记录"),
                                    )
                                } else {
                                    sec.child(v_flex().gap_0p5().children(rows))
                                }
                            }),
                    ),
            )
    }
}

// ============================================================================
// 单元测试（分支树构树/排序、未合并提交数解析、相对时间）
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_branch_tree_order_and_filter() {
        let raw = vec![
            "feature/b2".to_string(),
            "feature/b10".to_string(),
            "dev".to_string(),
            "main".to_string(),
            "bugfix/fix-1".to_string(),
        ];
        let tree = build_branch_tree(&raw, "local", false, Some("main"), None, "");
        // 根层直属分支在文件夹之前，且当前分支 main 置顶
        assert_eq!(tree.len(), 4);
        assert!(matches!(&tree[0], BranchTreeNode::Branch(b) if b.full_name == "main" && b.is_current));
        assert!(matches!(&tree[1], BranchTreeNode::Branch(b) if b.full_name == "dev"));
        assert!(matches!(&tree[2], BranchTreeNode::Dir(d) if d.name == "bugfix" && d.branch_count == 1));
        match &tree[3] {
            BranchTreeNode::Dir(d) => {
                assert_eq!(d.name, "feature");
                assert_eq!(d.branch_count, 2);
                assert!(matches!(&d.children[0], BranchTreeNode::Branch(b) if b.short_name == "b2"));
                assert!(matches!(&d.children[1], BranchTreeNode::Branch(b) if b.short_name == "b10"));
            }
            _ => panic!("预期 feature 目录节点"),
        }

        let filtered = build_branch_tree(&raw, "local", false, Some("main"), None, "FEATURE/");
        assert_eq!(count_branch_nodes(&filtered), 2);
    }

    #[test]
    fn test_parse_unmerged_count_and_detect() {
        assert_eq!(parse_unmerged_count("UNMERGED_COUNT:12 something"), Some(12));
        assert_eq!(parse_unmerged_count("unmerged_count:3"), Some(3));
        assert_eq!(parse_unmerged_count("该分支包含 5 个未合并提交"), Some(5));
        assert_eq!(parse_unmerged_count("包含7个未合并"), Some(7));
        assert_eq!(parse_unmerged_count("no number here"), None);

        let err_code = GitError::new(GitErrorCode::BranchNotMerged, "rejected");
        assert!(is_branch_not_merged_error(&err_code));
        let err_msg = GitError::new(GitErrorCode::Git2Error, "branch is not fully merged");
        assert!(is_branch_not_merged_error(&err_msg));
        let err_other = GitError::new(GitErrorCode::BranchNotFound, "missing");
        assert!(!is_branch_not_merged_error(&err_other));
    }

    #[test]
    fn test_format_relative_time() {
        let base = 1_700_000_000;
        assert_eq!(format_relative_time(base - 10, base), "刚刚");
        assert_eq!(format_relative_time(base - 180, base), "3 分钟前");
        assert_eq!(format_relative_time(base - 7_200, base), "2 小时前");
        assert_eq!(format_relative_time(base - 172_800, base), "2 天前");
        assert_eq!(format_relative_time(0, 3_000_000), "1970/1/1");
    }
}
