//! 词级行内差异引擎与并排对齐构造器（1:1 翻译自 `src/utils/inlineDiff.ts`）
//!
//! 功能：
//! 1. 基于词法分片（空白团 / 标识符·数字·CJK 汉字 / 单个标点）+ 首尾裁剪 + 扁平 LCS 计算词级差异
//! 2. 内置超长行、Token 数、相邻块规模及相似度熔断阈值，防止大 Diff 卡顿或碎高亮
//! 3. 为 Unified 与 Split 视图提供统一的相邻 DELETION / ADDITION 块配对数据

use shunt_core::{DiffLine, DiffLineType};
use std::collections::HashMap;

/// 单个行内渲染片段
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSegment {
    pub text: String,
    pub changed: bool,
}

/// 一对旧行/新行的行内词级比对结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineLineDiff {
    pub old_segments: Vec<InlineSegment>,
    pub new_segments: Vec<InlineSegment>,
}

/// 并排对比视图中的行对齐类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitRowKind {
    Context,
    Modified,
    Deleted,
    Added,
}

/// 并排对比视图中的单行对齐模型
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitDiffRow {
    /// 行在当前 Hunk 内的稳定序号
    pub row_index: usize,
    /// 对齐类型
    pub kind: SplitRowKind,
    /// 左侧（旧版本）行数据，无对应行时为 `None`
    pub left: Option<DiffLine>,
    /// 右侧（新版本）行数据，无对应行时为 `None`
    pub right: Option<DiffLine>,
    /// 左侧在 `hunk.lines` 中的原始索引（用于搜索映射）
    pub left_source_idx: Option<usize>,
    /// 右侧在 `hunk.lines` 中的原始索引（用于搜索映射）
    pub right_source_idx: Option<usize>,
    /// 左侧行内词级差异分段（仅 `Modified` 且满足阈值时存在）
    pub left_segments: Option<Vec<InlineSegment>>,
    /// 右侧行内词级差异分段（仅 `Modified` 且满足阈值时存在）
    pub right_segments: Option<Vec<InlineSegment>>,
}

/// 单行最大允许参与细粒度比对的字符长度
pub const MAX_INLINE_LINE_LENGTH: usize = 500;

/// 裁剪公共前后缀后允许参与 LCS 矩阵计算的最大词元数
pub const MAX_INLINE_TOKENS: usize = 180;

/// 单个相邻增删块允许参与行内配对的最大行数
pub const MAX_INLINE_BLOCK_LINES: usize = 60;

/// 最低非空白字符相似度熔断阈值（低于 0.22 时跳过词级强调）
pub const MIN_INLINE_SIMILARITY: f64 = 0.22;

/// 去除单行末尾的单个 CRLF、LF 或 CR 换行符（保留前导缩进与行尾空格）
pub fn strip_line_ending(content: &str) -> &str {
    if let Some(stripped) = content.strip_suffix("\r\n") {
        stripped
    } else if let Some(stripped) = content.strip_suffix('\n') {
        stripped
    } else if let Some(stripped) = content.strip_suffix('\r') {
        stripped
    } else {
        content
    }
}

/// 判断某行是否为 Git Diff 输出的“文件末尾无换行”元信息行
pub fn is_no_newline_marker(line: &DiffLine) -> bool {
    line.old_lineno.is_none()
        && line.new_lineno.is_none()
        && line.content.trim_start().starts_with("\\ No newline")
}

#[inline]
fn is_word_or_cjk_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' || ('\u{4e00}'..='\u{9fff}').contains(&ch)
}

#[inline]
fn is_inline_space(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// 将单行代码切分为词级 Token 切片（零拷贝，等效正则 `[ \t]+|[A-Za-z0-9_$\u4e00-\u9fff]+|[^\sA-Za-z0-9_$\u4e00-\u9fff]`）
pub fn tokenize_for_inline_diff(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }

    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();

    while let Some((start, ch)) = chars.next() {
        if is_inline_space(ch) {
            let mut end = start + ch.len_utf8();
            while let Some(&(idx, next_ch)) = chars.peek() {
                if is_inline_space(next_ch) {
                    end = idx + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(&text[start..end]);
        } else if is_word_or_cjk_char(ch) {
            let mut end = start + ch.len_utf8();
            while let Some(&(idx, next_ch)) = chars.peek() {
                if is_word_or_cjk_char(next_ch) {
                    end = idx + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(&text[start..end]);
        } else {
            // 标点符号或其他罕见空白字符单字符成词，避免原文丢失
            tokens.push(&text[start..start + ch.len_utf8()]);
        }
    }

    tokens
}

/// 合并相邻具有相同 `changed` 标记的片段
fn merge_segments(segments: Vec<InlineSegment>) -> Vec<InlineSegment> {
    let mut merged: Vec<InlineSegment> = Vec::with_capacity(segments.len());
    for seg in segments {
        if seg.text.is_empty() {
            continue;
        }
        if let Some(prev) = merged.last_mut()
            && prev.changed == seg.changed
        {
            prev.text.push_str(&seg.text);
        } else {
            merged.push(seg);
        }
    }
    merged
}

#[inline]
fn count_non_space_chars(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// 计算一对旧行与新行的词级行内差异
///
/// 若超长、中间段 Token 过多或相似度低于 0.22，返回 `None`（调用方保留整行柔和底色）。
pub fn compute_inline_diff(raw_old_text: &str, raw_new_text: &str) -> Option<InlineLineDiff> {
    let old_text = strip_line_ending(raw_old_text);
    let new_text = strip_line_ending(raw_new_text);

    if old_text == new_text {
        return Some(InlineLineDiff {
            old_segments: if old_text.is_empty() {
                Vec::new()
            } else {
                vec![InlineSegment {
                    text: old_text.to_string(),
                    changed: false,
                }]
            },
            new_segments: if new_text.is_empty() {
                Vec::new()
            } else {
                vec![InlineSegment {
                    text: new_text.to_string(),
                    changed: false,
                }]
            },
        });
    }

    if old_text.chars().count() > MAX_INLINE_LINE_LENGTH
        || new_text.chars().count() > MAX_INLINE_LINE_LENGTH
    {
        return None;
    }

    let old_tokens = tokenize_for_inline_diff(old_text);
    let new_tokens = tokenize_for_inline_diff(new_text);
    if old_tokens.is_empty() || new_tokens.is_empty() {
        return None;
    }

    // 裁剪最长公共前缀与最长公共后缀（保证不重叠）
    let min_len = old_tokens.len().min(new_tokens.len());
    let mut prefix_len = 0;
    while prefix_len < min_len && old_tokens[prefix_len] == new_tokens[prefix_len] {
        prefix_len += 1;
    }

    let max_suffix = min_len - prefix_len;
    let mut suffix_len = 0;
    while suffix_len < max_suffix
        && old_tokens[old_tokens.len() - 1 - suffix_len]
            == new_tokens[new_tokens.len() - 1 - suffix_len]
    {
        suffix_len += 1;
    }

    let mid_old = &old_tokens[prefix_len..old_tokens.len() - suffix_len];
    let mid_new = &new_tokens[prefix_len..new_tokens.len() - suffix_len];

    if mid_old.len() > MAX_INLINE_TOKENS || mid_new.len() > MAX_INLINE_TOKENS {
        return None;
    }

    let m = mid_old.len();
    let n = mid_new.len();
    let cols = n + 1;
    let mut dp = vec![0i32; (m + 1) * cols];

    // 逆序填充扁平化 LCS 动态规划表
    for i in (0..m).rev() {
        let row_offset = i * cols;
        let next_row_offset = (i + 1) * cols;
        let token_a = mid_old[i];
        for j in (0..n).rev() {
            if token_a == mid_new[j] {
                dp[row_offset + j] = dp[next_row_offset + j + 1] + 1;
            } else {
                let down = dp[next_row_offset + j];
                let right = dp[row_offset + j + 1];
                dp[row_offset + j] = if down >= right { down } else { right };
            }
        }
    }

    let mut old_segs = Vec::new();
    let mut new_segs = Vec::new();
    let mut matched_non_space_chars = 0usize;

    if prefix_len > 0 {
        let prefix_text = old_tokens[..prefix_len].concat();
        matched_non_space_chars += count_non_space_chars(&prefix_text);
        old_segs.push(InlineSegment {
            text: prefix_text.clone(),
            changed: false,
        });
        new_segs.push(InlineSegment {
            text: prefix_text,
            changed: false,
        });
    }

    let mut i = 0;
    let mut j = 0;
    while i < m && j < n {
        if mid_old[i] == mid_new[j] {
            let token = mid_old[i];
            matched_non_space_chars += count_non_space_chars(token);
            old_segs.push(InlineSegment {
                text: token.to_string(),
                changed: false,
            });
            new_segs.push(InlineSegment {
                text: token.to_string(),
                changed: false,
            });
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            old_segs.push(InlineSegment {
                text: mid_old[i].to_string(),
                changed: true,
            });
            i += 1;
        } else {
            new_segs.push(InlineSegment {
                text: mid_new[j].to_string(),
                changed: true,
            });
            j += 1;
        }
    }

    while i < m {
        old_segs.push(InlineSegment {
            text: mid_old[i].to_string(),
            changed: true,
        });
        i += 1;
    }
    while j < n {
        new_segs.push(InlineSegment {
            text: mid_new[j].to_string(),
            changed: true,
        });
        j += 1;
    }

    if suffix_len > 0 {
        let suffix_text = old_tokens[old_tokens.len() - suffix_len..].concat();
        matched_non_space_chars += count_non_space_chars(&suffix_text);
        old_segs.push(InlineSegment {
            text: suffix_text.clone(),
            changed: false,
        });
        new_segs.push(InlineSegment {
            text: suffix_text,
            changed: false,
        });
    }

    // 相似度熔断保护：几乎完全无关的两行跳过词级高亮
    let max_non_space = count_non_space_chars(old_text).max(count_non_space_chars(new_text));
    if max_non_space >= 6
        && (matched_non_space_chars as f64 / max_non_space as f64) < MIN_INLINE_SIMILARITY
    {
        return None;
    }

    Some(InlineLineDiff {
        old_segments: merge_segments(old_segs),
        new_segments: merge_segments(new_segs),
    })
}

/// 为 Unified Diff 单个 Hunk 预计算每行的词级行内差异映射（key 为行在 `hunk.lines` 中的索引）
pub fn compute_hunk_inline_diff_map(lines: &[DiffLine]) -> HashMap<usize, Vec<InlineSegment>> {
    let mut result = HashMap::new();
    let mut idx = 0;

    while idx < lines.len() {
        if lines[idx].line_type != DiffLineType::Deletion {
            idx += 1;
            continue;
        }

        let mut del_indices = Vec::new();
        while idx < lines.len() && lines[idx].line_type == DiffLineType::Deletion {
            del_indices.push(idx);
            idx += 1;
        }

        let mut add_indices = Vec::new();
        while idx < lines.len() && lines[idx].line_type == DiffLineType::Addition {
            add_indices.push(idx);
            idx += 1;
        }

        if add_indices.is_empty()
            || del_indices.len() > MAX_INLINE_BLOCK_LINES
            || add_indices.len() > MAX_INLINE_BLOCK_LINES
        {
            continue;
        }

        let pair_count = del_indices.len().min(add_indices.len());
        for k in 0..pair_count {
            let del_idx = del_indices[k];
            let add_idx = add_indices[k];
            if let Some(inline) =
                compute_inline_diff(&lines[del_idx].content, &lines[add_idx].content)
            {
                result.insert(del_idx, inline.old_segments);
                result.insert(add_idx, inline.new_segments);
            }
        }
    }

    result
}

/// 将单个 Hunk 的线性 `DiffLine` 转换为并排对比（Split）对齐行列表
pub fn build_split_rows(lines: &[DiffLine]) -> Vec<SplitDiffRow> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut idx = 0;
    let mut row_index = 0;

    while idx < lines.len() {
        let current = &lines[idx];

        if current.line_type == DiffLineType::Context {
            rows.push(SplitDiffRow {
                row_index,
                kind: SplitRowKind::Context,
                left: Some(current.clone()),
                right: Some(current.clone()),
                left_source_idx: Some(idx),
                right_source_idx: Some(idx),
                left_segments: None,
                right_segments: None,
            });
            row_index += 1;
            idx += 1;
            continue;
        }

        if current.line_type == DiffLineType::Deletion {
            let mut dels = Vec::new();
            while idx < lines.len() && lines[idx].line_type == DiffLineType::Deletion {
                dels.push((&lines[idx], idx));
                idx += 1;
            }

            let mut adds = Vec::new();
            while idx < lines.len() && lines[idx].line_type == DiffLineType::Addition {
                adds.push((&lines[idx], idx));
                idx += 1;
            }

            let allow_inline =
                dels.len() <= MAX_INLINE_BLOCK_LINES && adds.len() <= MAX_INLINE_BLOCK_LINES;
            let max_len = dels.len().max(adds.len());

            for k in 0..max_len {
                match (dels.get(k), adds.get(k)) {
                    (Some(&(d_line, d_idx)), Some(&(a_line, a_idx))) => {
                        let inline = if allow_inline {
                            compute_inline_diff(&d_line.content, &a_line.content)
                        } else {
                            None
                        };
                        let (left_segments, right_segments) = match inline {
                            Some(res) => (Some(res.old_segments), Some(res.new_segments)),
                            None => (None, None),
                        };
                        rows.push(SplitDiffRow {
                            row_index,
                            kind: SplitRowKind::Modified,
                            left: Some(d_line.clone()),
                            right: Some(a_line.clone()),
                            left_source_idx: Some(d_idx),
                            right_source_idx: Some(a_idx),
                            left_segments,
                            right_segments,
                        });
                    }
                    (Some(&(d_line, d_idx)), None) => {
                        rows.push(SplitDiffRow {
                            row_index,
                            kind: SplitRowKind::Deleted,
                            left: Some(d_line.clone()),
                            right: None,
                            left_source_idx: Some(d_idx),
                            right_source_idx: None,
                            left_segments: None,
                            right_segments: None,
                        });
                    }
                    (None, Some(&(a_line, a_idx))) => {
                        rows.push(SplitDiffRow {
                            row_index,
                            kind: SplitRowKind::Added,
                            left: None,
                            right: Some(a_line.clone()),
                            left_source_idx: None,
                            right_source_idx: Some(a_idx),
                            left_segments: None,
                            right_segments: None,
                        });
                    }
                    (None, None) => unreachable!(),
                }
                row_index += 1;
            }
            continue;
        }

        // 孤立出现的 ADDITION 行
        rows.push(SplitDiffRow {
            row_index,
            kind: SplitRowKind::Added,
            left: None,
            right: Some(current.clone()),
            left_source_idx: None,
            right_source_idx: Some(idx),
            left_segments: None,
            right_segments: None,
        });
        row_index += 1;
        idx += 1;
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(line_type: DiffLineType, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            line_type,
            old_lineno: old,
            new_lineno: new,
            content: text.to_string(),
        }
    }

    #[test]
    fn test_strip_line_ending_and_no_newline_marker() {
        assert_eq!(strip_line_ending("  abc  \r\n"), "  abc  ");
        assert_eq!(strip_line_ending("abc\n"), "abc");
        assert_eq!(strip_line_ending("abc\r"), "abc");
        assert_eq!(strip_line_ending("abc"), "abc");
        assert_eq!(strip_line_ending(""), "");

        let marker = mk_line(DiffLineType::Context, None, None, "\\ No newline at end of file\n");
        assert!(is_no_newline_marker(&marker));
        let normal = mk_line(DiffLineType::Context, Some(1), Some(1), "\\ No newline");
        assert!(!is_no_newline_marker(&normal));
    }

    #[test]
    fn test_compute_inline_diff_basic_and_cjk() {
        let diff = compute_inline_diff("let count = 1;\n", "let count = 2;\n").unwrap();
        assert_eq!(
            diff.old_segments,
            vec![
                InlineSegment { text: "let count = ".into(), changed: false },
                InlineSegment { text: "1".into(), changed: true },
                InlineSegment { text: ";".into(), changed: false },
            ]
        );
        assert_eq!(
            diff.new_segments,
            vec![
                InlineSegment { text: "let count = ".into(), changed: false },
                InlineSegment { text: "2".into(), changed: true },
                InlineSegment { text: ";".into(), changed: false },
            ]
        );

        let cjk = compute_inline_diff("提交消息：旧版本", "提交消息：新版本").unwrap();
        assert!(cjk.old_segments.iter().any(|s| s.changed && s.text == "旧版本"));
        assert!(cjk.new_segments.iter().any(|s| s.changed && s.text == "新版本"));
    }

    #[test]
    fn test_inline_diff_guards() {
        // 超长行熔断
        let long_a = "a".repeat(MAX_INLINE_LINE_LENGTH + 1);
        let long_b = format!("{}b", "a".repeat(MAX_INLINE_LINE_LENGTH));
        assert!(compute_inline_diff(&long_a, &long_b).is_none());

        // 相似度熔断（低于 22%）
        assert!(compute_inline_diff("completely different line one", "zzzzzzzz yyyy xxxx wwwwww").is_none());

        // 超过 60 行块熔断
        let mut big_lines = Vec::new();
        for i in 0..=MAX_INLINE_BLOCK_LINES {
            big_lines.push(mk_line(DiffLineType::Deletion, Some(i as u32 + 1), None, "let x = 1;"));
        }
        big_lines.push(mk_line(DiffLineType::Addition, None, Some(1), "let x = 2;"));
        assert!(compute_hunk_inline_diff_map(&big_lines).is_empty());
        let split_rows = build_split_rows(&big_lines);
        assert_eq!(split_rows.len(), MAX_INLINE_BLOCK_LINES + 1);
        assert_eq!(split_rows[0].kind, SplitRowKind::Modified);
        assert!(split_rows[0].left_segments.is_none());
    }

    #[test]
    fn test_build_split_rows_alignment() {
        let lines = vec![
            mk_line(DiffLineType::Context, Some(1), Some(1), "ctx"),
            mk_line(DiffLineType::Deletion, Some(2), None, "let a = 1;"),
            mk_line(DiffLineType::Deletion, Some(3), None, "removed_only"),
            mk_line(DiffLineType::Addition, None, Some(2), "let a = 2;"),
            mk_line(DiffLineType::Context, Some(4), Some(3), "end"),
            mk_line(DiffLineType::Addition, None, Some(4), "standalone"),
        ];

        let map = compute_hunk_inline_diff_map(&lines);
        assert!(map.contains_key(&1));
        assert!(map.contains_key(&3));
        assert!(!map.contains_key(&2));

        let rows = build_split_rows(&lines);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].kind, SplitRowKind::Context);
        assert_eq!(rows[1].kind, SplitRowKind::Modified);
        assert!(rows[1].left_segments.is_some());
        assert!(rows[1].right_segments.is_some());
        assert_eq!(rows[2].kind, SplitRowKind::Deleted);
        assert!(rows[2].right.is_none());
        assert_eq!(rows[3].kind, SplitRowKind::Context);
        assert_eq!(rows[4].kind, SplitRowKind::Added);
        assert!(rows[4].left.is_none());
    }
}
