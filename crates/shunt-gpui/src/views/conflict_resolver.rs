//! 内嵌四路合并冲突解决面板（1:1 复刻 `DiffViewer.tsx` 内嵌 `ConflictResolverPanel`）
//!
//! 支持：
//! - 2-way 与 diff3 3-way 冲突标记解析与逐块选择（Ours / Theirs / Both / 查看 Base / 重置）
//! - 四路内容查看切换：Merged（工作区）/ Ours（当前）/ Theirs（传入）/ Base（共同祖先）
//! - 自定义编辑模式（`TextareaState`）：快速填入四路内容、实时未清理标记警示、保存并标记已解决
//! - 二进制冲突友好占位、加载中与重新读取冲突内容、中止合并/操作二次确认

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, Context, Entity, FontStyle, HighlightStyle, StyledText, Subscription, Window, div,
    prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, Size, WindowExt,
    button::{Button, ButtonVariant, ButtonVariants},
    dialog::DialogButtonProps,
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    scroll::ScrollableElement,
    spinner::Spinner,
    v_flex,
};
use shunt_core::{ConflictStrategy, RepoState};

use crate::icons::{self, semantic};
use crate::state::GitAppState;
use crate::theme::{
    self, AppThemeMode, FONT_SIZE_BASE, FONT_SIZE_DIFF, FONT_SIZE_MICRO, FONT_SIZE_SM, FONT_SIZE_XS,
    GitPalette, RADIUS_MD, RADIUS_SM,
};
use crate::utils::syntax_highlight::{SyntaxLanguage, SyntaxTokenType, detect_language, tokenize_line};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConflictBlockChoice {
    Ours,
    Theirs,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConflictViewTab {
    /// 可视化逐块冲突解决视图（默认）
    Blocks,
    /// 四路只读对照查看（base / ours / theirs / merged）
    FourWay,
    /// 自定义编辑视图
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FourWaySource {
    Merged,
    Ours,
    Theirs,
    Base,
}

enum ConflictPart {
    Common {
        start_line: usize,
        lines: Vec<String>,
    },
    Conflict {
        id: usize,
        start_line: usize,
        ours_label: String,
        theirs_label: String,
        ours_lines: Vec<String>,
        base_lines: Option<Vec<String>>,
        theirs_lines: Vec<String>,
    },
}

struct ParsedConflictDoc {
    parts: Vec<ConflictPart>,
    conflict_count: usize,
    eol: &'static str,
    ends_with_newline: bool,
}

/// 解析 Git 冲突文本（兼容标准 2-way 与 diff3 3-way 标记）
fn parse_conflict_document(raw_text: &str) -> ParsedConflictDoc {
    let eol = if raw_text.contains("\r\n") { "\r\n" } else { "\n" };
    let ends_with_newline = raw_text.ends_with('\n');
    let normalized = raw_text.replace("\r\n", "\n");
    let mut all_lines: Vec<&str> = normalized.split('\n').collect();
    if ends_with_newline && all_lines.last() == Some(&"") {
        all_lines.pop();
    }

    let mut parts = Vec::new();
    let mut conflict_id = 0usize;
    let mut common_buf: Vec<String> = Vec::new();
    let mut common_start = 1usize;

    let flush_common = |parts: &mut Vec<ConflictPart>, buf: &mut Vec<String>, start: usize| {
        if !buf.is_empty() {
            parts.push(ConflictPart::Common {
                start_line: start,
                lines: std::mem::take(buf),
            });
        }
    };

    let mut i = 0usize;
    while i < all_lines.len() {
        let line = all_lines[i];
        if line.starts_with("<<<<<<<") {
            let start_idx = i;
            let label_slice = line[7..].trim();
            let ours_label = if label_slice.is_empty() {
                "HEAD（当前分支）".to_string()
            } else {
                label_slice.to_string()
            };
            let mut ours_lines = Vec::new();
            let mut base_lines: Option<Vec<String>> = None;
            let mut theirs_lines = Vec::new();
            let mut theirs_label = "传入更改".to_string();
            let mut stage = 0u8; // 0: ours, 1: base, 2: theirs
            let mut closed = false;

            let mut j = i + 1;
            while j < all_lines.len() {
                let cur = all_lines[j];
                if stage == 0 && cur.starts_with("|||||||") {
                    stage = 1;
                    base_lines = Some(Vec::new());
                } else if (stage == 0 || stage == 1) && cur.starts_with("=======") {
                    stage = 2;
                } else if stage == 2 && cur.starts_with(">>>>>>>") {
                    let t_label = cur[7..].trim();
                    if !t_label.is_empty() {
                        theirs_label = t_label.to_string();
                    }
                    closed = true;
                    j += 1;
                    break;
                } else if stage == 0 {
                    ours_lines.push(cur.to_string());
                } else if stage == 1 {
                    if let Some(ref mut bl) = base_lines {
                        bl.push(cur.to_string());
                    }
                } else {
                    theirs_lines.push(cur.to_string());
                }
                j += 1;
            }

            if closed {
                flush_common(&mut parts, &mut common_buf, common_start);
                parts.push(ConflictPart::Conflict {
                    id: conflict_id,
                    start_line: start_idx + 1,
                    ours_label,
                    theirs_label,
                    ours_lines,
                    base_lines,
                    theirs_lines,
                });
                conflict_id += 1;
                i = j;
                common_start = i + 1;
                continue;
            }
        }

        if common_buf.is_empty() {
            common_start = i + 1;
        }
        common_buf.push(line.to_string());
        i += 1;
    }

    flush_common(&mut parts, &mut common_buf, common_start);

    ParsedConflictDoc {
        parts,
        conflict_count: conflict_id,
        eol,
        ends_with_newline,
    }
}

/// 根据逐块选择结果合成最终文本（保留原换行符及末尾换行）
fn compose_resolved_conflict_text(
    doc: &ParsedConflictDoc,
    choices: &HashMap<usize, ConflictBlockChoice>,
) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    for part in &doc.parts {
        match part {
            ConflictPart::Common { lines, .. } => {
                out_lines.extend(lines.iter().cloned());
            }
            ConflictPart::Conflict {
                id,
                ours_label,
                theirs_label,
                ours_lines,
                base_lines,
                theirs_lines,
                ..
            } => match choices.get(id).copied() {
                Some(ConflictBlockChoice::Ours) => out_lines.extend(ours_lines.iter().cloned()),
                Some(ConflictBlockChoice::Theirs) => out_lines.extend(theirs_lines.iter().cloned()),
                Some(ConflictBlockChoice::Both) => {
                    out_lines.extend(ours_lines.iter().cloned());
                    out_lines.extend(theirs_lines.iter().cloned());
                }
                None => {
                    out_lines.push(format!("<<<<<<< {ours_label}"));
                    out_lines.extend(ours_lines.iter().cloned());
                    if let Some(bl) = base_lines {
                        out_lines.push("||||||| base".to_string());
                        out_lines.extend(bl.iter().cloned());
                    }
                    out_lines.push("=======".to_string());
                    out_lines.extend(theirs_lines.iter().cloned());
                    out_lines.push(format!(">>>>>>> {theirs_label}"));
                }
            },
        }
    }

    let mut text = out_lines.join(doc.eol);
    if doc.ends_with_newline && !text.is_empty() {
        text.push_str(doc.eol);
    }
    text
}

/// 检测文本中是否仍残留未清理的冲突标记行
fn has_remaining_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        line.starts_with("<<<<<<<") || line.starts_with("=======") || line.starts_with(">>>>>>>")
    })
}

/// 轻量单行语法着色 `StyledText`
fn render_syntax_line(line: &str, language: SyntaxLanguage, mode: AppThemeMode, p: &GitPalette) -> StyledText {
    if line.is_empty() {
        return StyledText::new(" ");
    }
    let tokens = tokenize_line(line, language);
    let mut highlights = Vec::with_capacity(tokens.len());
    let mut offset = 0usize;
    for tok in tokens {
        let len = tok.text.len();
        let end = offset + len;
        if end > offset {
            let color = theme::syntax_color(mode, tok.token_type);
            let font_style = if tok.token_type == SyntaxTokenType::Comment {
                Some(FontStyle::Italic)
            } else {
                None
            };
            if tok.token_type != SyntaxTokenType::Plain || color != p.text {
                highlights.push((
                    offset..end,
                    HighlightStyle {
                        color: Some(color),
                        font_style,
                        ..Default::default()
                    },
                ));
            }
        }
        offset = end;
    }
    StyledText::new(line.to_string()).with_highlights(highlights)
}

/// 冲突解决面板视图
pub struct ConflictResolverPanel {
    state: Entity<GitAppState>,
    custom_editor: Entity<TextareaState>,
    active_tab: ConflictViewTab,
    four_way_source: FourWaySource,
    block_choices: HashMap<usize, ConflictBlockChoice>,
    show_base_set: HashSet<usize>,
    last_conflict_key: Option<(String, String)>,
    last_requested_path: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl ConflictResolverPanel {
    /// 构造 `ConflictResolverPanel`
    pub fn new(state: Entity<GitAppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let custom_editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(18)
                .placeholder("在此手动编辑合并后的最终文件内容…")
        });

        let sub_state = cx.observe_in(&state, window, |this, state, window, cx| {
            this.sync_from_state(&state, window, cx);
        });

        let sub_editor = cx.subscribe(&custom_editor, |_this, _editor, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        Self {
            state,
            custom_editor,
            active_tab: ConflictViewTab::Blocks,
            four_way_source: FourWaySource::Merged,
            block_choices: HashMap::new(),
            show_base_set: HashSet::new(),
            last_conflict_key: None,
            last_requested_path: None,
            _subscriptions: vec![sub_state, sub_editor],
        }
    }

    fn sync_from_state(
        &mut self,
        state: &Entity<GitAppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (selected_conflict_path, content_pair, loading) = {
            let s = state.read(cx);
            let sel_path = s
                .selected_file
                .as_ref()
                .filter(|f| f.is_conflicted())
                .map(|f| f.path.clone());
            let pair = s
                .conflict_content
                .as_ref()
                .map(|c| (c.path.clone(), c.merged.clone()));
            (sel_path, pair, s.conflict_loading)
        };

        // 若选中冲突文件且尚无对应内容，自动防重拉取一次
        if let Some(ref path) = selected_conflict_path {
            let already_loaded = content_pair.as_ref().is_some_and(|(cp, _)| cp == path);
            if already_loaded {
                self.last_requested_path = Some(path.clone());
            } else if !loading && self.last_requested_path.as_deref() != Some(path.as_str()) {
                self.last_requested_path = Some(path.clone());
                state.update(cx, |s, cx| {
                    s.load_conflict_content(path.clone(), cx);
                });
            }
        } else {
            self.last_requested_path = None;
        }

        // 文件路径或 merged 原稿变更时重置局部解决状态
        if content_pair != self.last_conflict_key {
            self.last_conflict_key = content_pair.clone();
            self.active_tab = ConflictViewTab::Blocks;
            self.four_way_source = FourWaySource::Merged;
            self.block_choices.clear();
            self.show_base_set.clear();
            if let Some((_, merged)) = content_pair {
                self.custom_editor.update(cx, |ed, cx| {
                    ed.set_value(merged, window, cx);
                });
            }
        }
        cx.notify();
    }

    fn enter_custom_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial = {
            let s = self.state.read(cx);
            if let Some(cc) = s.conflict_content.as_ref() {
                let doc = parse_conflict_document(&cc.merged);
                if !self.block_choices.is_empty() {
                    compose_resolved_conflict_text(&doc, &self.block_choices)
                } else {
                    cc.merged.clone()
                }
            } else {
                String::new()
            }
        };
        self.custom_editor.update(cx, |ed, cx| {
            ed.set_value(initial, window, cx);
        });
        self.active_tab = ConflictViewTab::Custom;
        cx.notify();
    }

    fn fill_custom_from(&mut self, source: FourWaySource, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let s = self.state.read(cx);
            let Some(cc) = s.conflict_content.as_ref() else {
                return;
            };
            match source {
                FourWaySource::Ours => cc.ours.clone().unwrap_or_default(),
                FourWaySource::Theirs => cc.theirs.clone().unwrap_or_default(),
                FourWaySource::Base => cc.base.clone().unwrap_or_default(),
                FourWaySource::Merged => cc.merged.clone(),
            }
        };
        self.custom_editor.update(cx, |ed, cx| {
            ed.set_value(text, window, cx);
        });
        cx.notify();
    }

    fn fill_custom_both(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let s = self.state.read(cx);
            let Some(cc) = s.conflict_content.as_ref() else {
                return;
            };
            let doc = parse_conflict_document(&cc.merged);
            if doc.conflict_count > 0 {
                let mut all_both = HashMap::new();
                for i in 0..doc.conflict_count {
                    all_both.insert(i, ConflictBlockChoice::Both);
                }
                compose_resolved_conflict_text(&doc, &all_both)
            } else {
                let mut parts = Vec::new();
                if let Some(ref o) = cc.ours
                    && !o.is_empty()
                {
                    parts.push(o.as_str());
                }
                if let Some(ref t) = cc.theirs
                    && !t.is_empty()
                {
                    parts.push(t.as_str());
                }
                parts.join("\n")
            }
        };
        self.custom_editor.update(cx, |ed, cx| {
            ed.set_value(text, window, cx);
        });
        cx.notify();
    }

    fn open_abort_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        window.open_alert_dialog(cx, move |alert, _window, _cx| {
            let state = state.clone();
            alert
                .title("确认中止当前合并/操作？")
                .description(
                    "中止操作将取消正在进行的 Merge / Rebase / Cherry-pick / Revert 流程，并将工作区与暂存区还原至操作开始前的状态。\n\n警告：已手动编辑但尚未提交的冲突解决内容将会被丢弃。",
                )
                .button_props(
                    DialogButtonProps::default()
                        .show_cancel(true)
                        .cancel_text("取消")
                        .ok_text("确认中止操作")
                        .ok_variant(ButtonVariant::Danger),
                )
                .on_ok(move |_ev, _window, cx| {
                    state.update(cx, |s, cx| s.abort_operation(cx));
                    true
                })
        });
    }

    /// 渲染四路只读对照标签视图（base / ours / theirs / merged）
    fn render_four_way_view(
        &self,
        base: Option<&str>,
        ours: Option<&str>,
        theirs: Option<&str>,
        merged: &str,
        language: SyntaxLanguage,
        mode: AppThemeMode,
        p: &GitPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = [
            (FourWaySource::Merged, "Merged（工作区）", true),
            (FourWaySource::Ours, "Ours（当前分支）", ours.is_some()),
            (FourWaySource::Theirs, "Theirs（传入更改）", theirs.is_some()),
            (FourWaySource::Base, "Base（共同祖先）", base.is_some()),
        ];

        let active_text = match self.four_way_source {
            FourWaySource::Merged => Some(merged),
            FourWaySource::Ours => ours,
            FourWaySource::Theirs => theirs,
            FourWaySource::Base => base,
        };

        let mono_font = cx.theme().mono_font_family.clone();

        v_flex()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .px(px(12.0))
                    .py(px(6.0))
                    .gap(px(6.0))
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.border)
                    .flex_shrink_0()
                    .children(tabs.into_iter().map(|(src, label, has_data)| {
                        let active = self.four_way_source == src;
                        div()
                            .id(gpui::ElementId::Name(format!("conflict-4way-{label}").into()))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(RADIUS_SM))
                            .cursor_pointer()
                            .text_size(px(FONT_SIZE_XS))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .bg(if active { p.select } else { p.elevated })
                            .border_1()
                            .border_color(if active { p.accent.opacity(0.45) } else { p.border })
                            .text_color(if active {
                                p.accent
                            } else if has_data {
                                p.text
                            } else {
                                p.faint
                            })
                            .hover(|s| s.bg(p.hover))
                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                this.four_way_source = src;
                                cx.notify();
                            }))
                            .child(if has_data {
                                label.to_string()
                            } else {
                                format!("{label} (无)")
                            })
                    })),
            )
            .child(
                div()
                    .id("conflict-4way-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_scrollbar()
                    .bg(p.bg)
                    .p(px(8.0))
                    .child(match active_text {
                        Some(text) if !text.is_empty() => {
                            let lines: Vec<AnyElement> = text
                                .lines()
                                .enumerate()
                                .map(|(idx, line)| {
                                    h_flex()
                                        .w_full()
                                        .items_start()
                                        .line_height(px(22.0))
                                        .hover(|s| s.bg(p.hover.opacity(0.35)))
                                        .child(
                                            div()
                                                .w(px(44.0))
                                                .px(px(8.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .justify_end()
                                                .border_r_1()
                                                .border_color(p.border_muted)
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(p.faint.opacity(0.75))
                                                .child((idx + 1).to_string()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .px(px(10.0))
                                                .font_family(mono_font.clone())
                                                .text_size(px(FONT_SIZE_DIFF))
                                                .text_color(p.text)
                                                .child(render_syntax_line(line, language, mode, p)),
                                        )
                                        .into_any_element()
                                })
                                .collect();
                            v_flex().w_full().children(lines).into_any_element()
                        }
                        _ => div()
                            .p(px(24.0))
                            .text_size(px(FONT_SIZE_SM))
                            .text_color(p.faint)
                            .child("（该版本中不存在内容或文件已在对应分支中被删除）")
                            .into_any_element(),
                    }),
            )
            .into_any_element()
    }
}

impl Render for ConflictResolverPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mode, file_path, repo_state, conflict_content, conflict_loading, action_busy) = {
            let s = self.state.read(cx);
            (
                s.theme,
                s.selected_file
                    .as_ref()
                    .filter(|f| f.is_conflicted())
                    .map(|f| f.path.clone()),
                s.repo_info.as_ref().map_or(RepoState::Clean, |r| r.repo_state),
                s.conflict_content.clone(),
                s.conflict_loading,
                s.loading,
            )
        };
        let p = theme::palette(mode);
        let mono_font = cx.theme().mono_font_family.clone();

        let Some(file_path) = file_path else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.bg)
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.faint)
                .child("当前未选中冲突文件")
                .into_any_element();
        };

        if conflict_loading {
            return h_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .bg(p.bg)
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.muted)
                .child(Spinner::new().with_size(Size::Small).color(p.conflict))
                .child("正在加载三方冲突内容…")
                .into_any_element();
        }

        let Some(content) = conflict_content.filter(|c| c.path == file_path) else {
            let reload_path = file_path.clone();
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .p(px(32.0))
                .bg(p.bg)
                .child(icons::icon(semantic::ALERT_TRIANGLE).size(px(36.0)).text_color(p.conflict.opacity(0.8)))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child("尚未读取到该文件的冲突内容"),
                )
                .child(
                    Button::new("conflict-reload-btn")
                        .outline()
                        .small()
                        .icon(icons::icon(semantic::REFRESH).size(px(14.0)))
                        .label("重新读取冲突内容")
                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                            this.last_requested_path = Some(reload_path.clone());
                            this.state.update(cx, |s, cx| {
                                s.load_conflict_content(reload_path.clone(), cx);
                            });
                        })),
                )
                .into_any_element();
        };

        let language = detect_language(Some(&file_path));
        let parsed = parse_conflict_document(&content.merged);
        let resolved_count = self.block_choices.len();
        let all_blocks_chosen = parsed.conflict_count > 0 && resolved_count == parsed.conflict_count;
        let state_badge = match repo_state {
            RepoState::Rebase => "变基冲突",
            RepoState::CherryPick => "遴选冲突",
            RepoState::Revert => "回滚冲突",
            _ => "合并冲突",
        };
        let custom_draft = self.custom_editor.read(cx).value().to_string();
        let custom_has_markers = has_remaining_conflict_markers(&custom_draft);

        let path_ours = file_path.clone();
        let path_theirs = file_path.clone();
        let path_both = file_path.clone();
        let path_reload = file_path.clone();
        let path_save_blocks = file_path.clone();
        let path_save_custom = file_path.clone();
        let composed_for_save = if all_blocks_chosen {
            Some(compose_resolved_conflict_text(&parsed, &self.block_choices))
        } else {
            None
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .bg(p.bg)
            .overflow_hidden()
            // 顶部冲突操作主工具栏
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .bg(p.conflict_bg)
                    .border_b_1()
                    .border_color(p.conflict.opacity(0.3))
                    .flex_shrink_0()
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(
                                icons::icon(semantic::GIT_MERGE)
                                    .size(px(15.0))
                                    .text_color(p.conflict)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(px(FONT_SIZE_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.conflict)
                                    .child(state_badge),
                            )
                            .child(if content.is_binary {
                                div()
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.muted)
                                    .child("二进制冲突文件")
                                    .into_any_element()
                            } else if parsed.conflict_count > 0 {
                                h_flex()
                                    .gap(px(6.0))
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.text.opacity(0.9))
                                    .child(format!("共 {} 处冲突", parsed.conflict_count))
                                    .when(self.active_tab == ConflictViewTab::Blocks && resolved_count > 0, |el| {
                                        el.child(
                                            div()
                                                .text_color(p.added)
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .child(format!("（已选 {resolved_count}/{}）", parsed.conflict_count)),
                                        )
                                    })
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.muted)
                                    .child("工作区未检测到冲突标记（可能为删除/修改冲突或已手动编辑）")
                                    .into_any_element()
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                Button::new("conflict-reload-inline")
                                    .ghost()
                                    .xsmall()
                                    .disabled(action_busy)
                                    .icon(icons::icon(semantic::REFRESH).size(px(13.0)))
                                    .tooltip("重新读取冲突内容")
                                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                                        this.last_requested_path = Some(path_reload.clone());
                                        this.state.update(cx, |s, cx| {
                                            s.load_conflict_content(path_reload.clone(), cx);
                                        });
                                    })),
                            )
                            .child(
                                Button::new("conflict-use-ours")
                                    .outline()
                                    .xsmall()
                                    .disabled(action_busy)
                                    .label("采用当前更改 (Ours)")
                                    .tooltip("整文件采用当前分支更改 (Ours) 并标记已解决")
                                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                                        this.state.update(cx, |s, cx| {
                                            s.resolve_conflict(path_ours.clone(), ConflictStrategy::Ours, None, cx);
                                        });
                                    })),
                            )
                            .child(
                                Button::new("conflict-use-theirs")
                                    .outline()
                                    .xsmall()
                                    .disabled(action_busy)
                                    .label("采用传入更改 (Theirs)")
                                    .tooltip("整文件采用传入更改 (Theirs) 并标记已解决")
                                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                                        this.state.update(cx, |s, cx| {
                                            s.resolve_conflict(path_theirs.clone(), ConflictStrategy::Theirs, None, cx);
                                        });
                                    })),
                            )
                            .when(!content.is_binary, |el| {
                                el.child(
                                    Button::new("conflict-use-both")
                                        .outline()
                                        .xsmall()
                                        .disabled(action_busy)
                                        .label("保留两者 (Both)")
                                        .on_click(cx.listener(move |this, _ev, _w, cx| {
                                            this.state.update(cx, |s, cx| {
                                                s.resolve_conflict(path_both.clone(), ConflictStrategy::Both, None, cx);
                                            });
                                        })),
                                )
                                .child(
                                    Button::new("conflict-tab-4way")
                                        .outline()
                                        .xsmall()
                                        .disabled(action_busy)
                                        .bg(if self.active_tab == ConflictViewTab::FourWay {
                                            p.select
                                        } else {
                                            p.panel
                                        })
                                        .label(if self.active_tab == ConflictViewTab::FourWay {
                                            "返回冲突块视图"
                                        } else {
                                            "四路对比"
                                        })
                                        .on_click(cx.listener(|this, _ev, _w, cx| {
                                            this.active_tab = if this.active_tab == ConflictViewTab::FourWay {
                                                ConflictViewTab::Blocks
                                            } else {
                                                ConflictViewTab::FourWay
                                            };
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("conflict-tab-custom")
                                        .outline()
                                        .xsmall()
                                        .disabled(action_busy)
                                        .icon(icons::icon(semantic::EDIT_LINE).size(px(12.0)))
                                        .label(if self.active_tab == ConflictViewTab::Custom {
                                            "返回冲突块视图"
                                        } else {
                                            "自定义编辑"
                                        })
                                        .on_click(cx.listener(|this, _ev, window, cx| {
                                            if this.active_tab == ConflictViewTab::Custom {
                                                this.active_tab = ConflictViewTab::Blocks;
                                                cx.notify();
                                            } else {
                                                this.enter_custom_editor(window, cx);
                                            }
                                        })),
                                )
                            })
                            .when_some(composed_for_save, |el, composed| {
                                el.when(self.active_tab == ConflictViewTab::Blocks && !content.is_binary, |inner| {
                                    inner.child(
                                        Button::new("conflict-save-blocks")
                                            .primary()
                                            .xsmall()
                                            .disabled(action_busy)
                                            .icon(icons::icon(semantic::SAVE).size(px(12.0)))
                                            .label("保存并标记已解决")
                                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                this.state.update(cx, |s, cx| {
                                                    s.resolve_conflict(
                                                        path_save_blocks.clone(),
                                                        ConflictStrategy::Custom,
                                                        Some(composed.clone()),
                                                        cx,
                                                    );
                                                });
                                            })),
                                    )
                                })
                            })
                            .child(
                                Button::new("conflict-abort-btn")
                                    .danger()
                                    .xsmall()
                                    .disabled(action_busy)
                                    .label("中止合并/操作")
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.open_abort_dialog(window, cx);
                                    })),
                            ),
                    ),
            )
            // 主体区域
            .child(if content.is_binary {
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p(px(32.0))
                    .gap(px(10.0))
                    .child(icons::icon(semantic::BINARY).size(px(48.0)).text_color(p.conflict.opacity(0.75)))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("二进制文件发生合并冲突"),
                    )
                    .child(
                        div()
                            .max_w(px(420.0))
                            .text_size(px(FONT_SIZE_SM))
                            .text_color(p.muted)
                            .child("二进制文件无法进行文本行级合并。请通过上方操作栏选择「采用当前更改 (Ours)」或「采用传入更改 (Theirs)」以完成解决。"),
                    )
                    .into_any_element()
            } else if self.active_tab == ConflictViewTab::FourWay {
                self.render_four_way_view(
                    content.base.as_deref(),
                    content.ours.as_deref(),
                    content.theirs.as_deref(),
                    &content.merged,
                    language,
                    mode,
                    &p,
                    cx,
                )
            } else if self.active_tab == ConflictViewTab::Custom {
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .py(px(6.0))
                            .bg(p.panel)
                            .border_b_1()
                            .border_color(p.border)
                            .flex_shrink_0()
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .text_size(px(FONT_SIZE_SM))
                                    .text_color(p.muted)
                                    .child("快速填入：")
                                    .child(
                                        Button::new("conflict-fill-ours")
                                            .outline()
                                            .xsmall()
                                            .label("当前 (Ours)")
                                            .on_click(cx.listener(|this, _ev, w, cx| {
                                                this.fill_custom_from(FourWaySource::Ours, w, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("conflict-fill-theirs")
                                            .outline()
                                            .xsmall()
                                            .label("传入 (Theirs)")
                                            .on_click(cx.listener(|this, _ev, w, cx| {
                                                this.fill_custom_from(FourWaySource::Theirs, w, cx);
                                            })),
                                    )
                                    .when(content.base.is_some(), |el| {
                                        el.child(
                                            Button::new("conflict-fill-base")
                                                .outline()
                                                .xsmall()
                                                .label("共同祖先 (Base)")
                                                .on_click(cx.listener(|this, _ev, w, cx| {
                                                    this.fill_custom_from(FourWaySource::Base, w, cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("conflict-fill-both")
                                            .outline()
                                            .xsmall()
                                            .label("合并两者")
                                            .on_click(cx.listener(|this, _ev, w, cx| {
                                                this.fill_custom_both(w, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("conflict-fill-raw")
                                            .ghost()
                                            .xsmall()
                                            .label("还原冲突原稿")
                                            .on_click(cx.listener(|this, _ev, w, cx| {
                                                this.fill_custom_from(FourWaySource::Merged, w, cx);
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap(px(8.0))
                                    .when(custom_has_markers, |el| {
                                        el.child(
                                            h_flex()
                                                .gap(px(4.0))
                                                .text_size(px(FONT_SIZE_XS))
                                                .text_color(p.modified)
                                                .child(icons::icon(semantic::ALERT_TRIANGLE).size(px(13.0)))
                                                .child("仍检测到未清理的冲突标记"),
                                        )
                                    })
                                    .child(
                                        Button::new("conflict-save-custom")
                                            .primary()
                                            .xsmall()
                                            .disabled(action_busy)
                                            .loading(action_busy)
                                            .icon(icons::icon(semantic::SAVE).size(px(13.0)))
                                            .label("保存并标记已解决")
                                            .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                let draft = this.custom_editor.read(cx).value().to_string();
                                                this.state.update(cx, |s, cx| {
                                                    s.resolve_conflict(
                                                        path_save_custom.clone(),
                                                        ConflictStrategy::Custom,
                                                        Some(draft),
                                                        cx,
                                                    );
                                                });
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .p(px(12.0))
                            .bg(p.bg)
                            .child(
                                Textarea::new(&self.custom_editor)
                                    .appearance(false)
                                    .bordered(false)
                                    .size_full()
                                    .font_family(mono_font.clone())
                                    .text_size(px(FONT_SIZE_BASE))
                                    .text_color(p.text),
                            ),
                    )
                    .into_any_element()
            } else {
                // 可视化冲突块视图（默认）
                let mut children: Vec<AnyElement> = Vec::new();
                if parsed.conflict_count == 0 && (content.ours.is_some() || content.theirs.is_some()) {
                    children.push(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(12.0))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded(px(RADIUS_MD))
                                    .border_1()
                                    .border_color(p.accent.opacity(0.35))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .bg(p.accent.opacity(0.15))
                                            .border_b_1()
                                            .border_color(p.accent.opacity(0.25))
                                            .text_size(px(FONT_SIZE_SM))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.accent)
                                            .child("当前更改 (Ours)"),
                                    )
                                    .child(
                                        div()
                                            .p(px(12.0))
                                            .font_family(mono_font.clone())
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.text)
                                            .child(
                                                content
                                                    .ours
                                                    .clone()
                                                    .unwrap_or_else(|| "（该分支中已删除此文件）".to_string()),
                                            ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded(px(RADIUS_MD))
                                    .border_1()
                                    .border_color(p.added.opacity(0.35))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .bg(p.added_bg)
                                            .border_b_1()
                                            .border_color(p.added.opacity(0.25))
                                            .text_size(px(FONT_SIZE_SM))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.added)
                                            .child("传入更改 (Theirs)"),
                                    )
                                    .child(
                                        div()
                                            .p(px(12.0))
                                            .font_family(mono_font.clone())
                                            .text_size(px(FONT_SIZE_SM))
                                            .text_color(p.text)
                                            .child(
                                                content
                                                    .theirs
                                                    .clone()
                                                    .unwrap_or_else(|| "（传入分支中已删除此文件）".to_string()),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                } else {
                    for part in &parsed.parts {
                        match part {
                            ConflictPart::Common { start_line, lines } => {
                                let line_els: Vec<AnyElement> = lines
                                    .iter()
                                    .enumerate()
                                    .map(|(l_idx, line)| {
                                        h_flex()
                                            .w_full()
                                            .items_start()
                                            .line_height(px(22.0))
                                            .hover(|s| s.bg(p.hover.opacity(0.35)))
                                            .child(
                                                div()
                                                    .w(px(44.0))
                                                    .px(px(8.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .justify_end()
                                                    .border_r_1()
                                                    .border_color(p.border_muted)
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(FONT_SIZE_XS))
                                                    .text_color(p.faint.opacity(0.75))
                                                    .child((start_line + l_idx).to_string()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .px(px(12.0))
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(FONT_SIZE_DIFF))
                                                    .text_color(p.text)
                                                    .child(render_syntax_line(line, language, mode, &p)),
                                            )
                                            .into_any_element()
                                    })
                                    .collect();
                                children.push(
                                    v_flex()
                                        .w_full()
                                        .rounded(px(RADIUS_SM))
                                        .border_1()
                                        .border_color(p.border_muted.opacity(0.7))
                                        .bg(p.bg)
                                        .children(line_els)
                                        .into_any_element(),
                                );
                            }
                            ConflictPart::Conflict {
                                id,
                                start_line,
                                ours_label,
                                theirs_label,
                                ours_lines,
                                base_lines,
                                theirs_lines,
                            } => {
                                let block_id = *id;
                                let chosen = self.block_choices.get(&block_id).copied();
                                let show_base = self.show_base_set.contains(&block_id);
                                let has_base = base_lines.is_some();

                                let card_border = if chosen.is_some() {
                                    p.added.opacity(0.45)
                                } else {
                                    p.conflict.opacity(0.45)
                                };
                                let hdr_bg = if chosen.is_some() {
                                    p.added_bg
                                } else {
                                    p.conflict_bg
                                };

                                let ours_els: Vec<AnyElement> = if ours_lines.is_empty() {
                                    vec![
                                        div()
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .italic()
                                            .text_size(px(FONT_SIZE_XS))
                                            .text_color(p.faint)
                                            .child("（空内容）")
                                            .into_any_element(),
                                    ]
                                } else {
                                    ours_lines
                                        .iter()
                                        .map(|l| {
                                            h_flex()
                                                .w_full()
                                                .items_start()
                                                .line_height(px(22.0))
                                                .child(
                                                    div()
                                                        .w(px(32.0))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .justify_center()
                                                        .font_family(mono_font.clone())
                                                        .text_size(px(FONT_SIZE_XS))
                                                        .text_color(p.accent.opacity(0.7))
                                                        .child("<"),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px(px(8.0))
                                                        .font_family(mono_font.clone())
                                                        .text_size(px(FONT_SIZE_DIFF))
                                                        .text_color(p.text)
                                                        .child(render_syntax_line(l, language, mode, &p)),
                                                )
                                                .into_any_element()
                                        })
                                        .collect()
                                };

                                let theirs_els: Vec<AnyElement> = if theirs_lines.is_empty() {
                                    vec![
                                        div()
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .italic()
                                            .text_size(px(FONT_SIZE_XS))
                                            .text_color(p.faint)
                                            .child("（空内容）")
                                            .into_any_element(),
                                    ]
                                } else {
                                    theirs_lines
                                        .iter()
                                        .map(|l| {
                                            h_flex()
                                                .w_full()
                                                .items_start()
                                                .line_height(px(22.0))
                                                .child(
                                                    div()
                                                        .w(px(32.0))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .justify_center()
                                                        .font_family(mono_font.clone())
                                                        .text_size(px(FONT_SIZE_XS))
                                                        .text_color(p.added.opacity(0.7))
                                                        .child(">"),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px(px(8.0))
                                                        .font_family(mono_font.clone())
                                                        .text_size(px(FONT_SIZE_DIFF))
                                                        .text_color(p.text)
                                                        .child(render_syntax_line(l, language, mode, &p)),
                                                )
                                                .into_any_element()
                                        })
                                        .collect()
                                };

                                children.push(
                                    v_flex()
                                        .w_full()
                                        .rounded(px(RADIUS_MD))
                                        .border_1()
                                        .border_color(card_border)
                                        .overflow_hidden()
                                        // 块头部
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .flex_wrap()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .px(px(12.0))
                                                .py(px(6.0))
                                                .bg(hdr_bg)
                                                .border_b_1()
                                                .border_color(card_border.opacity(0.6))
                                                .child(
                                                    h_flex()
                                                        .gap(px(8.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(FONT_SIZE_SM))
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(if chosen.is_some() { p.added } else { p.conflict })
                                                                .child(format!("冲突 #{}", block_id + 1)),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(mono_font.clone())
                                                                .text_size(px(FONT_SIZE_XS))
                                                                .text_color(p.muted)
                                                                .child(format!("第 {start_line} 行起")),
                                                        )
                                                        .when_some(chosen, |el, ch| {
                                                            el.child(
                                                                div()
                                                                    .px(px(6.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(RADIUS_SM))
                                                                    .bg(p.added.opacity(0.2))
                                                                    .text_size(px(FONT_SIZE_XS))
                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                    .text_color(p.added)
                                                                    .child(match ch {
                                                                        ConflictBlockChoice::Ours => "已选：当前更改",
                                                                        ConflictBlockChoice::Theirs => "已选：传入更改",
                                                                        ConflictBlockChoice::Both => "已选：保留两者",
                                                                    }),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    h_flex()
                                                        .gap(px(4.0))
                                                        .child(
                                                            div()
                                                                .id(gpui::ElementId::Name(format!("cb-ours-{block_id}").into()))
                                                                .px(px(8.0))
                                                                .py(px(2.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .border_1()
                                                                .cursor_pointer()
                                                                .text_size(px(FONT_SIZE_XS))
                                                                .bg(if chosen == Some(ConflictBlockChoice::Ours) {
                                                                    p.accent
                                                                } else {
                                                                    p.panel
                                                                })
                                                                .border_color(if chosen == Some(ConflictBlockChoice::Ours) {
                                                                    p.accent
                                                                } else {
                                                                    p.accent.opacity(0.35)
                                                                })
                                                                .text_color(if chosen == Some(ConflictBlockChoice::Ours) {
                                                                    gpui::rgb(0xFFFFFF).into()
                                                                } else {
                                                                    p.accent
                                                                })
                                                                .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                                    this.block_choices.insert(block_id, ConflictBlockChoice::Ours);
                                                                    cx.notify();
                                                                }))
                                                                .child("用当前"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(gpui::ElementId::Name(format!("cb-theirs-{block_id}").into()))
                                                                .px(px(8.0))
                                                                .py(px(2.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .border_1()
                                                                .cursor_pointer()
                                                                .text_size(px(FONT_SIZE_XS))
                                                                .bg(if chosen == Some(ConflictBlockChoice::Theirs) {
                                                                    p.primary
                                                                } else {
                                                                    p.panel
                                                                })
                                                                .border_color(if chosen == Some(ConflictBlockChoice::Theirs) {
                                                                    p.primary
                                                                } else {
                                                                    p.added.opacity(0.35)
                                                                })
                                                                .text_color(if chosen == Some(ConflictBlockChoice::Theirs) {
                                                                    gpui::rgb(0xFFFFFF).into()
                                                                } else {
                                                                    p.added
                                                                })
                                                                .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                                    this.block_choices.insert(block_id, ConflictBlockChoice::Theirs);
                                                                    cx.notify();
                                                                }))
                                                                .child("用传入"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(gpui::ElementId::Name(format!("cb-both-{block_id}").into()))
                                                                .px(px(8.0))
                                                                .py(px(2.0))
                                                                .rounded(px(RADIUS_SM))
                                                                .border_1()
                                                                .cursor_pointer()
                                                                .text_size(px(FONT_SIZE_XS))
                                                                .bg(if chosen == Some(ConflictBlockChoice::Both) {
                                                                    p.renamed
                                                                } else {
                                                                    p.panel
                                                                })
                                                                .border_color(if chosen == Some(ConflictBlockChoice::Both) {
                                                                    p.renamed
                                                                } else {
                                                                    p.renamed.opacity(0.35)
                                                                })
                                                                .text_color(if chosen == Some(ConflictBlockChoice::Both) {
                                                                    gpui::rgb(0xFFFFFF).into()
                                                                } else {
                                                                    p.renamed
                                                                })
                                                                .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                                    this.block_choices.insert(block_id, ConflictBlockChoice::Both);
                                                                    cx.notify();
                                                                }))
                                                                .child("保留两者"),
                                                        )
                                                        .when(has_base, |el| {
                                                            el.child(
                                                                div()
                                                                    .id(gpui::ElementId::Name(format!("cb-base-{block_id}").into()))
                                                                    .px(px(8.0))
                                                                    .py(px(2.0))
                                                                    .rounded(px(RADIUS_SM))
                                                                    .border_1()
                                                                    .border_color(p.border)
                                                                    .bg(p.panel)
                                                                    .cursor_pointer()
                                                                    .text_size(px(FONT_SIZE_XS))
                                                                    .text_color(p.muted)
                                                                    .hover(|s| s.bg(p.hover))
                                                                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                                        if !this.show_base_set.remove(&block_id) {
                                                                            this.show_base_set.insert(block_id);
                                                                        }
                                                                        cx.notify();
                                                                    }))
                                                                    .child(if show_base { "隐藏 Base" } else { "查看 Base" }),
                                                            )
                                                        })
                                                        .when(chosen.is_some(), |el| {
                                                            el.child(
                                                                div()
                                                                    .id(gpui::ElementId::Name(format!("cb-reset-{block_id}").into()))
                                                                    .px(px(8.0))
                                                                    .py(px(2.0))
                                                                    .rounded(px(RADIUS_SM))
                                                                    .border_1()
                                                                    .border_color(p.border)
                                                                    .bg(p.panel)
                                                                    .cursor_pointer()
                                                                    .text_size(px(FONT_SIZE_XS))
                                                                    .text_color(p.muted)
                                                                    .hover(|s| s.bg(p.hover))
                                                                    .on_click(cx.listener(move |this, _ev, _w, cx| {
                                                                        this.block_choices.remove(&block_id);
                                                                        cx.notify();
                                                                    }))
                                                                    .child("重置"),
                                                            )
                                                        }),
                                                ),
                                        )
                                        // Ours 区块
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .border_b_1()
                                                .border_color(p.border_muted)
                                                .opacity(if chosen == Some(ConflictBlockChoice::Theirs) {
                                                    0.40
                                                } else {
                                                    1.0
                                                })
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .justify_between()
                                                        .px(px(12.0))
                                                        .py(px(2.0))
                                                        .bg(p.accent.opacity(0.15))
                                                        .text_size(px(FONT_SIZE_XS))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(p.accent)
                                                        .child(format!("当前更改 (Ours) · {ours_label}"))
                                                        .child(
                                                            div()
                                                                .font_family(mono_font.clone())
                                                                .text_size(px(FONT_SIZE_MICRO))
                                                                .opacity(0.8)
                                                                .child(format!("{} 行", ours_lines.len())),
                                                        ),
                                                )
                                                .child(v_flex().w_full().bg(p.accent.opacity(0.05)).children(ours_els)),
                                        )
                                        // Base 区块（diff3 且展开时）
                                        .when_some(base_lines.as_ref().filter(|_| show_base), |el, bl| {
                                            let base_els: Vec<AnyElement> = bl
                                                .iter()
                                                .map(|l| {
                                                    h_flex()
                                                        .w_full()
                                                        .items_start()
                                                        .line_height(px(22.0))
                                                        .child(
                                                            div()
                                                                .w(px(32.0))
                                                                .flex_shrink_0()
                                                                .flex()
                                                                .justify_center()
                                                                .font_family(mono_font.clone())
                                                                .text_size(px(FONT_SIZE_XS))
                                                                .text_color(p.faint)
                                                                .child("|"),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .px(px(8.0))
                                                                .font_family(mono_font.clone())
                                                                .text_size(px(FONT_SIZE_DIFF))
                                                                .text_color(p.muted)
                                                                .child(render_syntax_line(l, language, mode, &p)),
                                                        )
                                                        .into_any_element()
                                                })
                                                .collect();
                                            el.child(
                                                v_flex()
                                                    .w_full()
                                                    .border_b_1()
                                                    .border_color(p.border_muted)
                                                    .bg(p.panel.opacity(0.4))
                                                    .child(
                                                        div()
                                                            .px(px(12.0))
                                                            .py(px(2.0))
                                                            .bg(p.elevated)
                                                            .text_size(px(FONT_SIZE_XS))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(p.muted)
                                                            .child("共同祖先 (Base)"),
                                                    )
                                                    .children(base_els),
                                            )
                                        })
                                        // Theirs 区块
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .opacity(if chosen == Some(ConflictBlockChoice::Ours) {
                                                    0.40
                                                } else {
                                                    1.0
                                                })
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .justify_between()
                                                        .px(px(12.0))
                                                        .py(px(2.0))
                                                        .bg(p.added_bg)
                                                        .text_size(px(FONT_SIZE_XS))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(p.added)
                                                        .child(format!("传入更改 (Theirs) · {theirs_label}"))
                                                        .child(
                                                            div()
                                                                .font_family(mono_font.clone())
                                                                .text_size(px(FONT_SIZE_MICRO))
                                                                .opacity(0.8)
                                                                .child(format!("{} 行", theirs_lines.len())),
                                                        ),
                                                )
                                                .child(v_flex().w_full().bg(p.added_bg.opacity(0.4)).children(theirs_els)),
                                        )
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                }

                div()
                    .id("conflict-blocks-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_scrollbar()
                    .p(px(12.0))
                    .child(v_flex().w_full().gap(px(12.0)).children(children))
                    .into_any_element()
            })
            .into_any_element()
    }
}
