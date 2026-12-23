//! 并排代码差异对比渲染模块（1:1 复刻 `src/components/DiffViewer/SplitDiffView.tsx`）
//!
//! 负责：
//! 1. 将 `DiffHunk` 扁平化为供虚拟列表（`v_virtual_list`）消费的 `FlatSplitRow` 列表
//! 2. 导出 Unified 与 Split 共用的三层融合高亮文本构造器 `render_decorated_code_text`
//!    （语法着色 + 词级行内差异 + 搜索命中覆盖语法色）
//! 3. 使用 `gpui::canvas` + `PathBuilder` 绘制 `-45deg` 斜纹空侧占位背景
//! 4. 提供同步行号、吸顶双栏列头、Hunk 标题条及 Hunk 级操作按钮插槽

use std::collections::HashSet;

use gpui::{
    AnyElement, ElementId, FontStyle, FontWeight, HighlightStyle, Hsla, PathBuilder, Pixels,
    SharedString, Size, StyledText, UnderlineStyle, canvas, div, point, prelude::*, px, size,
};
use gpui_component::h_flex;
use shunt_core::{DiffHunk, DiffLine, DiffLineType};

use crate::icons::{self, semantic};
use crate::theme::{
    self, AppThemeMode, DIFF_ROW_HEIGHT, FONT_SIZE_DIFF, FONT_SIZE_MICRO, FONT_SIZE_SM,
    FONT_SIZE_XS, GitPalette,
};
use crate::utils::inline_diff::{
    InlineSegment, SplitDiffRow, SplitRowKind, build_split_rows, is_no_newline_marker,
    strip_line_ending,
};
use crate::utils::syntax_highlight::{
    SyntaxLanguage, SyntaxTokenType, compose_decorated_runs, find_line_search_ranges,
};

/// Hunk 标题栏定高（供 Unified 与 Split 虚拟列表共用）
pub const HUNK_HEADER_HEIGHT: f32 = 28.0;
/// 行号列定宽（px）
pub const GUTTER_WIDTH: f32 = 44.0;
/// 变更前缀（`+` / `-` / ` ` / `\`）列定宽（px）
pub const PREFIX_WIDTH: f32 = 20.0;

/// 扁平化 Split Diff 行（Hunk 标题条或左右对齐代码行）
#[derive(Debug, Clone)]
pub enum FlatSplitRow {
    Header {
        hunk_idx: usize,
        header: String,
        line_count: usize,
        is_collapsed: bool,
    },
    Row {
        hunk_idx: usize,
        row: SplitDiffRow,
    },
}

/// 构建扁平化 Split 行列表、对应行高数组与最长行索引（供 `v_virtual_list` 使用）
pub fn build_flat_split_rows(
    hunks: &[DiffHunk],
    collapsed_hunks: &HashSet<usize>,
) -> (Vec<FlatSplitRow>, Vec<Size<Pixels>>, usize) {
    let mut flat = Vec::new();
    let mut sizes = Vec::new();
    let mut longest_idx = 0usize;
    let mut max_width = 0.0f32;

    for (hunk_idx, hunk) in hunks.iter().enumerate() {
        let is_collapsed = collapsed_hunks.contains(&hunk_idx);
        let header_w = estimate_text_px(&hunk.header) + 260.0;
        if header_w > max_width {
            max_width = header_w;
            longest_idx = flat.len();
        }
        flat.push(FlatSplitRow::Header {
            hunk_idx,
            header: hunk.header.clone(),
            line_count: hunk.lines.len(),
            is_collapsed,
        });
        sizes.push(size(px(header_w), px(HUNK_HEADER_HEIGHT)));

        if !is_collapsed {
            for row in build_split_rows(&hunk.lines) {
                let row_w = estimate_split_row_width(&row);
                if row_w > max_width {
                    max_width = row_w;
                    longest_idx = flat.len();
                }
                flat.push(FlatSplitRow::Row { hunk_idx, row });
                sizes.push(size(px(row_w), px(DIFF_ROW_HEIGHT)));
            }
        }
    }

    (flat, sizes, longest_idx)
}

/// 粗略估算单行文本显示宽度（用于虚拟列表横向滚动测宽）
pub fn estimate_text_px(text: &str) -> f32 {
    let clean = strip_line_ending(text);
    let mut units = 0.0f32;
    for ch in clean.chars() {
        if ch == '\t' {
            units += 4.0;
        } else if ch.is_ascii() {
            units += 1.0;
        } else {
            // 中日韩等宽字符按约 1.8 个西文字符宽估算
            units += 1.8;
        }
    }
    units * 7.6
}

/// 估算 Split 双栏行所需总宽度
pub fn estimate_split_row_width(row: &SplitDiffRow) -> f32 {
    let left_w = row
        .left
        .as_ref()
        .map_or(0.0, |l| estimate_text_px(&l.content));
    let right_w = row
        .right
        .as_ref()
        .map_or(0.0, |r| estimate_text_px(&r.content));
    let side_w = (left_w.max(right_w) + GUTTER_WIDTH + PREFIX_WIDTH + 32.0).max(320.0);
    side_w * 2.0
}

/// 渲染 Unified 与 Split 共用的三层融合高亮代码文本：
/// 语法着色 + 行内词级差异底色 + 搜索命中（聚焦命中覆盖语法色）
#[allow(clippy::too_many_arguments)]
pub fn render_decorated_code_text(
    raw_content: &str,
    language: SyntaxLanguage,
    inline_segments: Option<&[InlineSegment]>,
    inline_bg: Option<Hsla>,
    search_query: &str,
    search_case_sensitive: bool,
    match_prefix: &str,
    active_match_key: Option<&str>,
    mode: AppThemeMode,
    p: &GitPalette,
) -> StyledText {
    let clean_text = strip_line_ending(raw_content);
    if clean_text.is_empty() {
        return StyledText::new(" ");
    }

    let search_ranges = if !search_query.is_empty() {
        let r = find_line_search_ranges(clean_text, search_query, search_case_sensitive, match_prefix);
        if r.is_empty() { None } else { Some(r) }
    } else {
        None
    };

    let runs = compose_decorated_runs(
        clean_text,
        language,
        inline_segments,
        search_ranges.as_deref(),
        active_match_key,
    );

    let mut highlights = Vec::with_capacity(runs.len());
    let mut offset = 0usize;

    for run in runs {
        let end = offset + run.text.len();
        if end > offset {
            let mut style = HighlightStyle::default();
            let mut has_style = false;

            if run.is_active_match && run.match_key.is_some() {
                // 当前聚焦搜索命中：覆盖语法着色并加醒目底色、粗体与底部强调线
                style.background_color = Some(p.search_active_bg);
                style.color = Some(p.search_active_fg);
                style.font_weight = Some(FontWeight::BOLD);
                style.underline = Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(p.search_active_border),
                    wavy: false,
                });
                has_style = true;
            } else {
                let syntax_col = theme::syntax_color(mode, run.token_type);
                if run.token_type != SyntaxTokenType::Plain || syntax_col != p.text {
                    style.color = Some(syntax_col);
                    has_style = true;
                }
                if run.token_type == SyntaxTokenType::Comment {
                    style.font_style = Some(FontStyle::Italic);
                    has_style = true;
                }
                if run.match_key.is_some() {
                    style.background_color = Some(p.search_hit_bg);
                    has_style = true;
                } else if run.inline_changed
                    && let Some(bg) = inline_bg
                {
                    style.background_color = Some(bg);
                    has_style = true;
                }
            }

            if has_style {
                highlights.push((offset..end, style));
            }
        }
        offset = end;
    }

    StyledText::new(clean_text.to_string()).with_highlights(highlights)
}

/// 绘制 `-45deg` 等距斜纹空侧占位背景（对应 `repeating-linear-gradient(-45deg, ...)`）
pub fn render_diagonal_stripes(stripe_color: Hsla, bg_color: Hsla) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .bg(bg_color)
        .overflow_hidden()
        .child(
            canvas(
                move |bounds, _window, _cx| bounds,
                move |bounds, _, window, _cx| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 0.0 || h <= 0.0 {
                        return;
                    }
                    let origin_x = f32::from(bounds.origin.x);
                    let origin_y = f32::from(bounds.origin.y);
                    let step = 6.0f32;
                    let mut builder = PathBuilder::stroke(px(1.0));
                    // 覆盖整块矩形的 45° 斜线族：x - y = c
                    let mut offset = -h;
                    while offset < w + h {
                        builder.move_to(point(px(origin_x + offset), px(origin_y + h)));
                        builder.line_to(point(px(origin_x + offset + h), px(origin_y)));
                        offset += step;
                    }
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, stripe_color);
                    }
                },
            )
            .size_full(),
        )
}

/// 渲染 Split 视图吸顶双栏列标题（变更前 OLD / 变更后 NEW）
pub fn render_split_column_header(p: &GitPalette, mono_font: SharedString) -> impl IntoElement {
    h_flex()
        .w_full()
        .flex_shrink_0()
        .bg(p.panel)
        .border_b_1()
        .border_color(p.border)
        .text_size(px(FONT_SIZE_XS))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.muted)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_between()
                .px(px(12.0))
                .py(px(4.0))
                .border_r_1()
                .border_color(p.border)
                .child("变更前（旧版本）")
                .child(
                    div()
                        .font_family(mono_font.clone())
                        .text_size(px(FONT_SIZE_MICRO))
                        .text_color(p.faint)
                        .child("OLD"),
                ),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_between()
                .px(px(12.0))
                .py(px(4.0))
                .child("变更后（新版本）")
                .child(
                    div()
                        .font_family(mono_font)
                        .text_size(px(FONT_SIZE_MICRO))
                        .text_color(p.faint)
                        .child("NEW"),
                ),
        )
}

/// 渲染 Unified 与 Split 共用的 Hunk 标题条（支持折叠切换与右侧注入操作按钮）
pub fn render_hunk_header(
    id: ElementId,
    header_text: &str,
    line_count: usize,
    is_collapsed: bool,
    p: &GitPalette,
    mono_font: SharedString,
    actions: Vec<AnyElement>,
    on_toggle: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .h(px(HUNK_HEADER_HEIGHT))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .bg(p.panel)
        .border_b_1()
        .border_color(p.border_muted.opacity(0.85))
        .cursor_pointer()
        .hover(|s| s.bg(p.hover))
        .on_click(move |_ev, window, cx| {
            on_toggle(window, cx);
        })
        .child(
            icons::icon(if is_collapsed {
                semantic::CHEVRON_RIGHT
            } else {
                semantic::CHEVRON_DOWN
            })
            .size(px(14.0))
            .text_color(p.faint)
            .flex_shrink_0(),
        )
        .child(
            div()
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_SM))
                .text_color(p.accent.opacity(0.92))
                .truncate()
                .child(header_text.to_string()),
        )
        .child(
            div()
                .text_size(px(FONT_SIZE_XS))
                .text_color(p.faint)
                .flex_shrink_0()
                .child(format!("{line_count} 行")),
        )
        .when(!actions.is_empty(), |el| {
            el.child(
                h_flex()
                    .ml_auto()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .children(actions),
            )
        })
        .into_any_element()
}

/// 渲染 Split 视图中的单侧单元格（行号 + 前缀 + 三层着色代码；空侧绘制斜纹占位背景）
#[allow(clippy::too_many_arguments)]
fn render_split_side_cell(
    line: Option<&DiffLine>,
    is_left: bool,
    hunk_idx: usize,
    row: &SplitDiffRow,
    language: SyntaxLanguage,
    word_wrap: bool,
    search_query: &str,
    search_case_sensitive: bool,
    active_match_key: Option<&str>,
    mode: AppThemeMode,
    p: &GitPalette,
    mono_font: SharedString,
) -> AnyElement {
    let Some(line) = line else {
        // 空侧斜纹占位背景
        return div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(word_wrap, |el| el.min_h(px(DIFF_ROW_HEIGHT)))
            .when(!word_wrap, |el| el.h(px(DIFF_ROW_HEIGHT)))
            .flex()
            .items_stretch()
            .child(render_diagonal_stripes(p.split_stripe_bg, p.panel.opacity(0.45)))
            .child(
                div()
                    .w(px(GUTTER_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(p.border_muted.opacity(0.7)),
            )
            .child(div().w(px(PREFIX_WIDTH)).flex_shrink_0())
            .child(div().flex_1().min_w_0().px(px(8.0)).child(" "))
            .into_any_element();
    };

    let is_marker = is_no_newline_marker(line);
    let is_deletion = is_left && line.line_type == DiffLineType::Deletion;
    let is_addition = !is_left && line.line_type == DiffLineType::Addition;

    let (row_bg, hover_bg, gutter_bg, prefix_color, prefix) = if is_deletion {
        (p.deleted_bg, p.deleted_bg_em, p.deleted_bg, p.deleted, "-")
    } else if is_addition {
        (p.added_bg, p.added_bg_em, p.added_bg, p.added, "+")
    } else if is_marker {
        (p.panel.opacity(0.4), p.panel.opacity(0.55), p.panel.opacity(0.4), p.faint, "\\")
    } else {
        (
            gpui::transparent_black(),
            p.hover.opacity(0.4),
            p.panel.opacity(0.25),
            p.faint.opacity(0.6),
            " ",
        )
    };

    let lineno = if is_left { line.old_lineno } else { line.new_lineno };
    let segments = if is_left {
        row.left_segments.as_deref()
    } else {
        row.right_segments.as_deref()
    };
    let inline_bg = if is_left {
        Some(p.inline_del_bg)
    } else {
        Some(p.inline_add_bg)
    };

    // context 行左右共享左侧键前缀，搜索计数仅计一次且两侧同步高亮
    let match_prefix = if row.kind == SplitRowKind::Context || is_left {
        format!("s:{hunk_idx}:{}:L", row.row_index)
    } else {
        format!("s:{hunk_idx}:{}:R", row.row_index)
    };

    let code_el = if is_marker {
        div()
            .italic()
            .text_color(p.faint)
            .child(strip_line_ending(&line.content).to_string())
            .into_any_element()
    } else {
        render_decorated_code_text(
            &line.content,
            language,
            segments,
            inline_bg,
            search_query,
            search_case_sensitive,
            &match_prefix,
            active_match_key,
            mode,
            p,
        )
        .into_any_element()
    };

    h_flex()
        .flex_1()
        .min_w_0()
        .items_stretch()
        .when(word_wrap, |el| el.min_h(px(DIFF_ROW_HEIGHT)))
        .when(!word_wrap, |el| el.h(px(DIFF_ROW_HEIGHT)))
        .line_height(px(DIFF_ROW_HEIGHT))
        .bg(row_bg)
        .hover(move |s| s.bg(hover_bg))
        .child(
            div()
                .w(px(GUTTER_WIDTH))
                .px(px(6.0))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .items_center()
                .bg(gutter_bg)
                .border_r_1()
                .border_color(p.border_muted.opacity(0.8))
                .font_family(mono_font.clone())
                .text_size(px(FONT_SIZE_XS))
                .text_color(p.faint.opacity(0.8))
                .child(lineno.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(
            div()
                .w(px(PREFIX_WIDTH))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .items_center()
                .font_family(mono_font.clone())
                .text_size(px(FONT_SIZE_SM))
                .text_color(prefix_color)
                .child(prefix),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(8.0))
                .font_family(mono_font)
                .text_size(px(FONT_SIZE_DIFF))
                .text_color(p.text)
                .when(!word_wrap, |el| el.whitespace_nowrap())
                .child(code_el),
        )
        .into_any_element()
}

/// 渲染一行完整的 Split 并排对比行（左列 + 中线 + 右列）
#[allow(clippy::too_many_arguments)]
pub fn render_split_row(
    hunk_idx: usize,
    row: &SplitDiffRow,
    language: SyntaxLanguage,
    word_wrap: bool,
    search_query: &str,
    search_case_sensitive: bool,
    active_match_key: Option<&str>,
    mode: AppThemeMode,
    p: &GitPalette,
    mono_font: SharedString,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_stretch()
        .when(word_wrap, |el| el.min_h(px(DIFF_ROW_HEIGHT)))
        .when(!word_wrap, |el| el.h(px(DIFF_ROW_HEIGHT)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .border_r_1()
                .border_color(p.border)
                .child(render_split_side_cell(
                    row.left.as_ref(),
                    true,
                    hunk_idx,
                    row,
                    language,
                    word_wrap,
                    search_query,
                    search_case_sensitive,
                    active_match_key,
                    mode,
                    p,
                    mono_font.clone(),
                )),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .child(render_split_side_cell(
                    row.right.as_ref(),
                    false,
                    hunk_idx,
                    row,
                    language,
                    word_wrap,
                    search_query,
                    search_case_sensitive,
                    active_match_key,
                    mode,
                    p,
                    mono_font,
                )),
        )
        .into_any_element()
}
