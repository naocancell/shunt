//! 零依赖轻量词法着色与三层区间融合器（1:1 翻译自 `src/utils/syntaxHighlight.ts`）
//!
//! 特性：
//! 1. 完整覆盖 15 种语言推断与全部关键字/内置类型集合
//! 2. 全程基于 UTF-8 字符边界安全扫描，O(N) 线性无回溯，带 1000 字符超长行熔断
//! 3. 搜索命中查找对 Unicode 大小写折叠长度变化完全免疫（绝不 panic）
//! 4. 三层区间融合器无损合成语法 Token、词级行内差异与搜索高亮

use crate::utils::inline_diff::InlineSegment;

/// 支持的语法高亮语言枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxLanguage {
    TypeScript,
    JavaScript,
    Rust,
    Python,
    Go,
    Json,
    Css,
    Html,
    Markdown,
    Toml,
    Yaml,
    Shell,
    Sql,
    CLike,
    Plain,
}

/// 词法 Token 语义类别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxTokenType {
    Plain,
    Comment,
    String,
    Keyword,
    Number,
    Type,
    Property,
    Punctuation,
}

/// 单个词法 Token
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxToken {
    pub text: String,
    pub token_type: SyntaxTokenType,
}

/// 单行内搜索命中范围（UTF-8 字节区间，左闭右开）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatchRange {
    pub start: usize,
    pub end: usize,
    /// 命中点唯一键（格式 `{key_prefix}:{occurrence}`），用于判断聚焦高亮
    pub match_key: String,
}

/// 融合语法着色 + 行内词级差异 + 搜索高亮后的最终渲染单元
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecoratedRun {
    pub text: String,
    pub token_type: SyntaxTokenType,
    pub inline_changed: bool,
    pub match_key: Option<String>,
    pub is_active_match: bool,
}

/// 单行最大参与语法高亮的字符长度
pub const MAX_HIGHLIGHT_LINE_LENGTH: usize = 1000;

/// 根据文件路径或扩展名推断高亮语言
pub fn detect_language(file_path: Option<&str>) -> SyntaxLanguage {
    let Some(path) = file_path else {
        return SyntaxLanguage::Plain;
    };
    let normalized = path.replace('\\', "/");
    let file_name = match normalized.rfind('/') {
        Some(idx) => &normalized[idx + 1..],
        None => &normalized,
    }
    .to_ascii_lowercase();

    match file_name.as_str() {
        "dockerfile" | "makefile" => return SyntaxLanguage::Shell,
        "cargo.lock" => return SyntaxLanguage::Toml,
        _ => {}
    }

    let Some(dot_idx) = file_name.rfind('.') else {
        return SyntaxLanguage::Plain;
    };
    if dot_idx == 0 {
        return SyntaxLanguage::Plain;
    }
    match &file_name[dot_idx + 1..] {
        "ts" | "tsx" | "mts" | "cts" => SyntaxLanguage::TypeScript,
        "js" | "jsx" | "mjs" | "cjs" => SyntaxLanguage::JavaScript,
        "rs" => SyntaxLanguage::Rust,
        "py" | "pyi" => SyntaxLanguage::Python,
        "go" => SyntaxLanguage::Go,
        "json" | "jsonc" => SyntaxLanguage::Json,
        "css" | "scss" | "less" => SyntaxLanguage::Css,
        "html" | "htm" | "xml" | "svg" | "vue" => SyntaxLanguage::Html,
        "md" | "mdx" => SyntaxLanguage::Markdown,
        "toml" | "ini" | "cfg" => SyntaxLanguage::Toml,
        "yaml" | "yml" => SyntaxLanguage::Yaml,
        "sh" | "bash" | "zsh" | "ps1" => SyntaxLanguage::Shell,
        "sql" => SyntaxLanguage::Sql,
        "c" | "h" | "cpp" | "cc" | "hpp" | "java" | "kt" | "cs" | "swift" => SyntaxLanguage::CLike,
        _ => SyntaxLanguage::Plain,
    }
}

// ============================================================================
// 各语言关键字与内置类型词典（完整 1:1 拷贝自 src/utils/syntaxHighlight.ts）
// ============================================================================

#[inline]
fn is_js_ts_keyword(w: &str) -> bool {
    matches!(
        w,
        "as" | "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
            | "debugger" | "declare" | "default" | "delete" | "do" | "else" | "enum" | "export"
            | "extends" | "false" | "finally" | "for" | "from" | "function" | "get" | "if"
            | "implements" | "import" | "in" | "infer" | "instanceof" | "interface" | "is"
            | "keyof" | "let" | "namespace" | "new" | "null" | "of" | "override" | "private"
            | "protected" | "public" | "readonly" | "return" | "satisfies" | "set" | "static"
            | "super" | "switch" | "this" | "throw" | "true" | "try" | "type" | "typeof"
            | "undefined" | "var" | "void" | "while" | "with" | "yield"
    )
}

#[inline]
fn is_js_ts_type(w: &str) -> bool {
    matches!(
        w,
        "any" | "bigint" | "boolean" | "never" | "number" | "object" | "string" | "symbol"
            | "unknown" | "Array" | "Map" | "Set" | "Promise" | "Record" | "Partial"
            | "Required" | "Readonly" | "ReadonlySet" | "Pick" | "Omit" | "React" | "FC"
            | "ReactNode"
    )
}

#[inline]
fn is_rust_keyword(w: &str) -> bool {
    matches!(
        w,
        "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn" | "else"
            | "enum" | "extern" | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop"
            | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self" | "Self"
            | "static" | "struct" | "super" | "trait" | "true" | "type" | "unsafe" | "use"
            | "where" | "while"
    )
}

#[inline]
fn is_rust_type(w: &str) -> bool {
    matches!(
        w,
        "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize"
            | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64"
            | "String" | "Vec" | "Option" | "Result" | "Box" | "Arc" | "Rc" | "HashMap"
            | "HashSet" | "BTreeMap" | "BTreeSet" | "Path" | "PathBuf" | "Some" | "None"
            | "Ok" | "Err"
    )
}

#[inline]
fn is_python_keyword(w: &str) -> bool {
    matches!(
        w,
        "and" | "as" | "assert" | "async" | "await" | "break" | "class" | "continue" | "def"
            | "del" | "elif" | "else" | "except" | "False" | "finally" | "for" | "from"
            | "global" | "if" | "import" | "in" | "is" | "lambda" | "None" | "nonlocal" | "not"
            | "or" | "pass" | "raise" | "return" | "True" | "try" | "while" | "with" | "yield"
            | "match" | "case"
    )
}

#[inline]
fn is_python_type(w: &str) -> bool {
    matches!(
        w,
        "int" | "float" | "str" | "bool" | "list" | "dict" | "set" | "tuple" | "bytes"
            | "object" | "Any" | "Optional" | "Union" | "List" | "Dict" | "Tuple" | "Set"
            | "self"
    )
}

#[inline]
fn is_go_keyword(w: &str) -> bool {
    matches!(
        w,
        "break" | "case" | "chan" | "const" | "continue" | "default" | "defer" | "else"
            | "fallthrough" | "for" | "func" | "go" | "goto" | "if" | "import" | "interface"
            | "map" | "package" | "range" | "return" | "select" | "struct" | "switch" | "type"
            | "var" | "true" | "false" | "nil" | "iota"
    )
}

#[inline]
fn is_go_type(w: &str) -> bool {
    matches!(
        w,
        "any" | "bool" | "byte" | "comparable" | "error" | "float32" | "float64" | "int"
            | "int8" | "int16" | "int32" | "int64" | "rune" | "string" | "uint" | "uint8"
            | "uint16" | "uint32" | "uint64" | "uintptr"
    )
}

#[inline]
fn is_shell_keyword(w: &str) -> bool {
    matches!(
        w,
        "if" | "then" | "else" | "elif" | "fi" | "for" | "in" | "do" | "done" | "while"
            | "until" | "case" | "esac" | "function" | "return" | "exit" | "export" | "local"
            | "readonly" | "set" | "unset" | "echo" | "cd" | "true" | "false" | "param"
    )
}

#[inline]
fn is_sql_keyword(w: &str) -> bool {
    matches!(
        w,
        "SELECT" | "FROM" | "WHERE" | "INSERT" | "INTO" | "VALUES" | "UPDATE" | "SET"
            | "DELETE" | "CREATE" | "TABLE" | "INDEX" | "ALTER" | "DROP" | "JOIN" | "LEFT"
            | "RIGHT" | "INNER" | "OUTER" | "ON" | "AS" | "AND" | "OR" | "NOT" | "NULL" | "IS"
            | "IN" | "ORDER" | "BY" | "GROUP" | "HAVING" | "LIMIT" | "OFFSET" | "DISTINCT"
            | "PRIMARY" | "KEY" | "DEFAULT" | "TRUE" | "FALSE" | "CASE" | "WHEN" | "THEN"
            | "END"
    )
}

#[inline]
fn is_clike_keyword(w: &str) -> bool {
    matches!(
        w,
        "auto" | "break" | "case" | "catch" | "class" | "const" | "continue" | "default"
            | "do" | "else" | "enum" | "explicit" | "extern" | "false" | "final" | "finally"
            | "for" | "if" | "implements" | "import" | "inline" | "interface" | "namespace"
            | "new" | "null" | "nullptr" | "override" | "package" | "private" | "protected"
            | "public" | "return" | "sizeof" | "static" | "struct" | "super" | "switch"
            | "template" | "this" | "throw" | "throws" | "true" | "try" | "typedef"
            | "typename" | "using" | "virtual" | "void" | "volatile" | "while"
    )
}

#[inline]
fn is_clike_type(w: &str) -> bool {
    matches!(
        w,
        "bool" | "byte" | "char" | "double" | "float" | "int" | "long" | "short" | "signed"
            | "unsigned" | "size_t" | "uint8_t" | "uint32_t" | "uint64_t" | "int32_t"
            | "int64_t" | "string" | "String" | "Object" | "List" | "Map" | "Set" | "vector"
    )
}

// ============================================================================
// UTF-8 字节安全字符判断与扫描辅助函数
// ============================================================================

#[inline]
fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '$'
}

#[inline]
fn is_ident_part(ch: char) -> bool {
    is_ident_start(ch) || ch.is_ascii_digit()
}

#[inline]
fn is_pascal_case_type(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    let mut has_any_rest = false;
    let mut has_lower = false;
    for ch in chars {
        has_any_rest = true;
        if ch.is_ascii_lowercase() {
            has_lower = true;
            break;
        }
    }
    has_any_rest && has_lower
}

#[inline]
fn next_char_at(line: &str, idx: usize) -> Option<(char, usize)> {
    let ch = line[idx..].chars().next()?;
    Some((ch, idx + ch.len_utf8()))
}

fn push_token(tokens: &mut Vec<SyntaxToken>, text: &str, token_type: SyntaxTokenType) {
    if text.is_empty() {
        return;
    }
    if let Some(prev) = tokens.last_mut()
        && prev.token_type == token_type
    {
        prev.text.push_str(text);
    } else {
        tokens.push(SyntaxToken {
            text: text.to_string(),
            token_type,
        });
    }
}

/// 扫描带反斜杠转义的引号字符串，返回结束后的 UTF-8 字节偏移
fn scan_quoted_string(line: &str, start: usize, quote: char) -> usize {
    let mut i = start + quote.len_utf8();
    while i < line.len() {
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '\\' {
            // 跳过转义字符本身及其后一个完整 UTF-8 字符
            i = match next_char_at(line, next_i) {
                Some((_, after_escaped)) => after_escaped,
                None => line.len(),
            };
            continue;
        }
        if ch == quote {
            return next_i;
        }
        i = next_i;
    }
    line.len()
}

/// 扫描数字字面量（支持 `0x/0b/0o` 前缀、下划线、小数、科学计数法、Rust 后缀与 CSS 单位）
fn scan_number(line: &str, start: usize) -> usize {
    let mut i = start;
    if line[i..].starts_with('0')
        && let Some((prefix, after_prefix)) = next_char_at(line, i + 1)
        && matches!(prefix, 'x' | 'X' | 'b' | 'B' | 'o' | 'O')
    {
        i = after_prefix;
        while let Some((c, next_i)) = next_char_at(line, i) {
            if c.is_ascii_hexdigit() || c == '_' {
                i = next_i;
            } else {
                break;
            }
        }
        return i;
    }

    while let Some((c, next_i)) = next_char_at(line, i) {
        if c.is_ascii_digit() || c == '_' {
            i = next_i;
        } else {
            break;
        }
    }

    if line[i..].starts_with('.')
        && let Some((next_ch, _)) = next_char_at(line, i + 1)
        && next_ch.is_ascii_digit()
    {
        i += 1;
        while let Some((c, next_i)) = next_char_at(line, i) {
            if c.is_ascii_digit() || c == '_' {
                i = next_i;
            } else {
                break;
            }
        }
    }

    if let Some((e_ch, after_e)) = next_char_at(line, i)
        && (e_ch == 'e' || e_ch == 'E')
    {
        i = after_e;
        if let Some((sign, after_sign)) = next_char_at(line, i)
            && (sign == '+' || sign == '-')
        {
            i = after_sign;
        }
        while let Some((c, next_i)) = next_char_at(line, i) {
            if c.is_ascii_digit() || c == '_' {
                i = next_i;
            } else {
                break;
            }
        }
    }

    // 兼容 Rust 数值后缀（如 10u8）或 CSS 单位（如 14px, 50%）
    while let Some((c, next_i)) = next_char_at(line, i) {
        if c.is_ascii_alphabetic() || c == '%' {
            i = next_i;
        } else {
            break;
        }
    }
    i
}

/// JSON 单行高亮
fn tokenize_json_line(line: &str) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        if line[i..].starts_with("//") {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '"' {
            let end = scan_quoted_string(line, i, '"');
            let mut look = end;
            while let Some((lc, next_look)) = next_char_at(line, look) {
                if lc == ' ' || lc == '\t' {
                    look = next_look;
                } else {
                    break;
                }
            }
            let is_key = line[look..].starts_with(':');
            push_token(
                &mut tokens,
                &line[i..end],
                if is_key {
                    SyntaxTokenType::Property
                } else {
                    SyntaxTokenType::String
                },
            );
            i = end;
            continue;
        }
        if ch.is_ascii_digit()
            || (ch == '-' && next_char_at(line, next_i).is_some_and(|(c, _)| c.is_ascii_digit()))
        {
            let end = scan_number(line, if ch == '-' { next_i } else { i });
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Number);
            i = end;
            continue;
        }
        if is_ident_start(ch) {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if is_ident_part(c) {
                    end = ne;
                } else {
                    break;
                }
            }
            let word = &line[i..end];
            let token_type = if matches!(word, "true" | "false" | "null") {
                SyntaxTokenType::Keyword
            } else {
                SyntaxTokenType::Plain
            };
            push_token(&mut tokens, word, token_type);
            i = end;
            continue;
        }
        if matches!(ch, '{' | '}' | '[' | ']' | ',' | ':') {
            push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Punctuation);
            i = next_i;
            continue;
        }
        push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
        i = next_i;
    }
    tokens
}

/// Markdown 单行高亮
fn tokenize_markdown_line(line: &str) -> Vec<SyntaxToken> {
    let trimmed = line.trim_start();
    // 判定 1..=6 个 `#` 后紧跟空白
    let hash_count = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hash_count)
        && trimmed[hash_count..].chars().next().is_some_and(|c| c.is_whitespace())
    {
        return vec![SyntaxToken {
            text: line.to_string(),
            token_type: SyntaxTokenType::Keyword,
        }];
    }
    if trimmed.starts_with("```") || trimmed.starts_with('>') {
        return vec![SyntaxToken {
            text: line.to_string(),
            token_type: SyntaxTokenType::Comment,
        }];
    }

    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '`' {
            let end = scan_quoted_string(line, i, '`');
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
            i = end;
        } else if ch == '[' || ch == ']' {
            push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Type);
            i = next_i;
        } else {
            push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
            i = next_i;
        }
    }
    tokens
}

/// YAML / TOML 配置类单行高亮
fn tokenize_config_line(line: &str, is_toml: bool) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![SyntaxToken {
            text: line.to_string(),
            token_type: SyntaxTokenType::Comment,
        }];
    }
    if is_toml
        && trimmed.starts_with('[')
        && let Some(close_idx) = line.find(']')
        && close_idx > 0
    {
        push_token(&mut tokens, &line[..=close_idx], SyntaxTokenType::Type);
        if close_idx + 1 < line.len() {
            push_token(&mut tokens, &line[close_idx + 1..], SyntaxTokenType::Plain);
        }
        return tokens;
    }

    let sep = if is_toml { '=' } else { ':' };
    let mut sep_idx = None;
    let mut in_quote: Option<char> = None;
    let mut scan = 0;
    while scan < line.len() {
        let Some((ch, next_scan)) = next_char_at(line, scan) else {
            break;
        };
        if let Some(q) = in_quote {
            if ch == '\\' {
                scan = match next_char_at(line, next_scan) {
                    Some((_, after)) => after,
                    None => line.len(),
                };
                continue;
            }
            if ch == q {
                in_quote = None;
            }
            scan = next_scan;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
        } else if ch == '#' {
            break;
        } else if ch == sep {
            sep_idx = Some(scan);
            break;
        }
        scan = next_scan;
    }

    let mut i = 0;
    if let Some(pos) = sep_idx
        && pos > 0
    {
        push_token(&mut tokens, &line[..pos], SyntaxTokenType::Property);
        push_token(&mut tokens, &line[pos..pos + 1], SyntaxTokenType::Punctuation);
        i = pos + 1;
    }

    while i < line.len() {
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '#' {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }
        if ch == '"' || ch == '\'' {
            let end = scan_quoted_string(line, i, ch);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
            i = end;
            continue;
        }
        if ch.is_ascii_digit() {
            let end = scan_number(line, i);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Number);
            i = end;
            continue;
        }
        if is_ident_start(ch) {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if is_ident_part(c) || c == '-' {
                    end = ne;
                } else {
                    break;
                }
            }
            let word = &line[i..end];
            let token_type = if matches!(word, "true" | "false" | "null" | "yes" | "no") {
                SyntaxTokenType::Keyword
            } else {
                SyntaxTokenType::Plain
            };
            push_token(&mut tokens, word, token_type);
            i = end;
            continue;
        }
        push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
        i = next_i;
    }
    tokens
}

/// HTML / XML / SVG 标签行高亮
fn tokenize_html_line(line: &str) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        if line[i..].starts_with("<!--") {
            let end = match line[i + 4..].find("-->") {
                Some(rel) => i + 4 + rel + 3,
                None => line.len(),
            };
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Comment);
            i = end;
            continue;
        }
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '<' {
            push_token(&mut tokens, "<", SyntaxTokenType::Punctuation);
            i = next_i;
            if let Some((prefix, after_prefix)) = next_char_at(line, i)
                && (prefix == '/' || prefix == '!')
            {
                push_token(&mut tokens, &line[i..after_prefix], SyntaxTokenType::Punctuation);
                i = after_prefix;
            }
            let tag_start = i;
            while let Some((c, ne)) = next_char_at(line, i) {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-') {
                    i = ne;
                } else {
                    break;
                }
            }
            if i > tag_start {
                push_token(&mut tokens, &line[tag_start..i], SyntaxTokenType::Keyword);
            }
            while i < line.len() {
                let Some((ac, next_ac)) = next_char_at(line, i) else {
                    break;
                };
                if ac == '>' {
                    push_token(&mut tokens, ">", SyntaxTokenType::Punctuation);
                    i = next_ac;
                    break;
                }
                if ac == '"' || ac == '\'' {
                    let end = scan_quoted_string(line, i, ac);
                    push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
                    i = end;
                } else if ac.is_ascii_alphabetic() || matches!(ac, '_' | ':' | '@' | '-') {
                    let mut end = next_ac;
                    while let Some((c, ne)) = next_char_at(line, end) {
                        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '@' | '-') {
                            end = ne;
                        } else {
                            break;
                        }
                    }
                    push_token(&mut tokens, &line[i..end], SyntaxTokenType::Property);
                    i = end;
                } else if ac == '=' || ac == '/' {
                    push_token(&mut tokens, &line[i..next_ac], SyntaxTokenType::Punctuation);
                    i = next_ac;
                } else {
                    push_token(&mut tokens, &line[i..next_ac], SyntaxTokenType::Plain);
                    i = next_ac;
                }
            }
            continue;
        }
        push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
        i = next_i;
    }
    tokens
}

/// CSS / SCSS / LESS 单行高亮
fn tokenize_css_line(line: &str) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        if line[i..].starts_with("/*") {
            let end = match line[i + 2..].find("*/") {
                Some(rel) => i + 2 + rel + 2,
                None => line.len(),
            };
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Comment);
            i = end;
            continue;
        }
        if line[i..].starts_with("//") {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }
        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };
        if ch == '"' || ch == '\'' {
            let end = scan_quoted_string(line, i, ch);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
            i = end;
            continue;
        }
        if ch == '@' || ch == '#' {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    end = ne;
                } else {
                    break;
                }
            }
            push_token(
                &mut tokens,
                &line[i..end],
                if ch == '@' {
                    SyntaxTokenType::Keyword
                } else {
                    SyntaxTokenType::Number
                },
            );
            i = end;
            continue;
        }
        if ch.is_ascii_digit() {
            let end = scan_number(line, i);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Number);
            i = end;
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '-' {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    end = ne;
                } else {
                    break;
                }
            }
            let word = &line[i..end];
            let mut look = end;
            while let Some((lc, next_look)) = next_char_at(line, look) {
                if lc == ' ' {
                    look = next_look;
                } else {
                    break;
                }
            }
            let token_type = if word.starts_with("--") || line[look..].starts_with(':') {
                SyntaxTokenType::Property
            } else {
                SyntaxTokenType::Plain
            };
            push_token(&mut tokens, word, token_type);
            i = end;
            continue;
        }
        if matches!(ch, '{' | '}' | ':' | ';' | ',' | '(' | ')') {
            push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Punctuation);
            i = next_i;
            continue;
        }
        push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
        i = next_i;
    }
    tokens
}

/// 通用编程语言单行高亮（TS/JS/Rust/Python/Go/Shell/SQL/CLike）
fn tokenize_code_line(line: &str, lang: SyntaxLanguage) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    let has_slash_comment = matches!(
        lang,
        SyntaxLanguage::TypeScript
            | SyntaxLanguage::JavaScript
            | SyntaxLanguage::Rust
            | SyntaxLanguage::Go
            | SyntaxLanguage::CLike
    );
    let has_hash_comment = matches!(lang, SyntaxLanguage::Python | SyntaxLanguage::Shell);
    let has_dash_comment = lang == SyntaxLanguage::Sql;
    let allow_backtick = matches!(
        lang,
        SyntaxLanguage::TypeScript
            | SyntaxLanguage::JavaScript
            | SyntaxLanguage::Go
            | SyntaxLanguage::Shell
    );

    let mut i = 0;
    while i < line.len() {
        if has_slash_comment && line[i..].starts_with("//") {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }
        if has_slash_comment && line[i..].starts_with("/*") {
            let end = match line[i + 2..].find("*/") {
                Some(rel) => i + 2 + rel + 2,
                None => line.len(),
            };
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Comment);
            i = end;
            continue;
        }
        if has_hash_comment && line[i..].starts_with('#') {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }
        if has_dash_comment && line[i..].starts_with("--") {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Comment);
            break;
        }

        let Some((ch, next_i)) = next_char_at(line, i) else {
            break;
        };

        // 装饰器（Python/TS/JS）或 Rust 属性 #[...] / #![...]
        if ch == '@'
            && matches!(
                lang,
                SyntaxLanguage::Python | SyntaxLanguage::TypeScript | SyntaxLanguage::JavaScript
            )
        {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if is_ident_part(c) || c == '.' {
                    end = ne;
                } else {
                    break;
                }
            }
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Type);
            i = end;
            continue;
        }
        if lang == SyntaxLanguage::Rust
            && ch == '#'
            && (line[next_i..].starts_with('[') || line[next_i..].starts_with("!["))
        {
            push_token(&mut tokens, &line[i..], SyntaxTokenType::Type);
            break;
        }

        if ch == '"' || (allow_backtick && ch == '`') {
            let end = scan_quoted_string(line, i, ch);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
            i = end;
            continue;
        }

        if ch == '\'' {
            if lang == SyntaxLanguage::Rust {
                // 区分字符字面量 `'x'` / `'\n'` 与生命周期 `'a` / `'static`
                let is_char_literal = match next_char_at(line, next_i) {
                    Some(('\\', after_slash)) => next_char_at(line, after_slash)
                        .and_then(|(_, after_esc)| next_char_at(line, after_esc))
                        .is_some_and(|(closing, _)| closing == '\''),
                    Some((_, after_ch)) => {
                        next_char_at(line, after_ch).is_some_and(|(closing, _)| closing == '\'')
                    }
                    None => false,
                };
                if is_char_literal {
                    let end = scan_quoted_string(line, i, '\'');
                    push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
                    i = end;
                    continue;
                }
                if let Some((lc, after_lc)) = next_char_at(line, next_i)
                    && is_ident_start(lc)
                {
                    let mut end = after_lc;
                    while let Some((c, ne)) = next_char_at(line, end) {
                        if is_ident_part(c) {
                            end = ne;
                        } else {
                            break;
                        }
                    }
                    push_token(&mut tokens, &line[i..end], SyntaxTokenType::Type);
                    i = end;
                    continue;
                }
                push_token(&mut tokens, "'", SyntaxTokenType::Punctuation);
                i = next_i;
                continue;
            }
            let end = scan_quoted_string(line, i, '\'');
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::String);
            i = end;
            continue;
        }

        if ch.is_ascii_digit() {
            let end = scan_number(line, i);
            push_token(&mut tokens, &line[i..end], SyntaxTokenType::Number);
            i = end;
            continue;
        }

        if is_ident_start(ch) {
            let mut end = next_i;
            while let Some((c, ne)) = next_char_at(line, end) {
                if is_ident_part(c) {
                    end = ne;
                } else {
                    break;
                }
            }
            let word = &line[i..end];

            if lang == SyntaxLanguage::Rust && line[end..].starts_with('!') {
                push_token(&mut tokens, &line[i..end + 1], SyntaxTokenType::Type);
                i = end + 1;
                continue;
            }

            let is_kw = match lang {
                SyntaxLanguage::TypeScript | SyntaxLanguage::JavaScript => is_js_ts_keyword(word),
                SyntaxLanguage::Rust => is_rust_keyword(word),
                SyntaxLanguage::Python => is_python_keyword(word),
                SyntaxLanguage::Go => is_go_keyword(word),
                SyntaxLanguage::Shell => is_shell_keyword(word),
                SyntaxLanguage::Sql => is_sql_keyword(&word.to_ascii_uppercase()),
                _ => is_clike_keyword(word),
            };
            let is_ty = match lang {
                SyntaxLanguage::TypeScript | SyntaxLanguage::JavaScript => is_js_ts_type(word),
                SyntaxLanguage::Rust => is_rust_type(word),
                SyntaxLanguage::Python => is_python_type(word),
                SyntaxLanguage::Go => is_go_type(word),
                SyntaxLanguage::Shell | SyntaxLanguage::Sql => false,
                _ => is_clike_type(word),
            };

            let token_type = if is_kw {
                SyntaxTokenType::Keyword
            } else if is_ty || is_pascal_case_type(word) {
                SyntaxTokenType::Type
            } else {
                SyntaxTokenType::Plain
            };
            push_token(&mut tokens, word, token_type);
            i = end;
            continue;
        }

        if matches!(ch, '{' | '}' | '[' | ']' | '(' | ')' | ',' | ';') {
            push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Punctuation);
            i = next_i;
            continue;
        }

        push_token(&mut tokens, &line[i..next_i], SyntaxTokenType::Plain);
        i = next_i;
    }

    tokens
}

/// 对单行代码执行轻量词法着色
pub fn tokenize_line(line: &str, language: SyntaxLanguage) -> Vec<SyntaxToken> {
    if line.is_empty() {
        return Vec::new();
    }
    if language == SyntaxLanguage::Plain || line.chars().count() > MAX_HIGHLIGHT_LINE_LENGTH {
        return vec![SyntaxToken {
            text: line.to_string(),
            token_type: SyntaxTokenType::Plain,
        }];
    }

    match language {
        SyntaxLanguage::Json => tokenize_json_line(line),
        SyntaxLanguage::Markdown => tokenize_markdown_line(line),
        SyntaxLanguage::Toml => tokenize_config_line(line, true),
        SyntaxLanguage::Yaml => tokenize_config_line(line, false),
        SyntaxLanguage::Html => tokenize_html_line(line),
        SyntaxLanguage::Css => tokenize_css_line(line),
        _ => tokenize_code_line(line, language),
    }
}

/// 在单行文本中查找全部非重叠搜索命中区间（UTF-8 字符边界完全安全）
///
/// 即使发生 Unicode 大小写折叠字节长度变化（如 `İ` -> `i\u{307}`），返回的 `start`/`end`
/// 也始终严格落在原始 `text` 的合法 UTF-8 字符边界上，绝不 panic。
pub fn find_line_search_ranges(
    text: &str,
    query: &str,
    case_sensitive: bool,
    key_prefix: &str,
) -> Vec<SearchMatchRange> {
    if text.is_empty() || query.is_empty() {
        return Vec::new();
    }

    let mut ranges = Vec::new();
    let mut occurrence = 0usize;

    if case_sensitive {
        let mut start = 0;
        while start + query.len() <= text.len() {
            let Some(rel) = text[start..].find(query) else {
                break;
            };
            let match_start = start + rel;
            let match_end = match_start + query.len();
            ranges.push(SearchMatchRange {
                start: match_start,
                end: match_end,
                match_key: format!("{key_prefix}:{occurrence}"),
            });
            occurrence += 1;
            start = match_end;
        }
        return ranges;
    }

    // 大小写不敏感路径：构建折叠串并逐字符记录到原始字节范围的精确映射
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }

    let mut folded = String::with_capacity(text.len());
    // 每个折叠字符起始字节位置对应的原始 `(orig_start, orig_end)`
    let mut char_map: Vec<(usize, usize, usize)> = Vec::with_capacity(text.chars().count());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            let folded_start = folded.len();
            folded.push(lower_ch);
            char_map.push((folded_start, orig_start, orig_end));
        }
    }

    let mut search_from = 0usize;
    while search_from + needle.len() <= folded.len() {
        let Some(rel) = folded[search_from..].find(&needle) else {
            break;
        };
        let match_start = search_from + rel;
        let match_end = match_start + needle.len();

        // 通过二分定位覆盖 `[match_start, match_end)` 的原始字符边界
        let first_idx = char_map.partition_point(|&(fs, _, _)| fs < match_start);
        let first_idx = first_idx.min(char_map.len().saturating_sub(1));
        let last_idx = char_map
            .partition_point(|&(fs, _, _)| fs < match_end)
            .saturating_sub(1)
            .max(first_idx);

        let orig_start = char_map[first_idx].1;
        let orig_end = char_map[last_idx].2;

        if orig_end > orig_start
            && text.is_char_boundary(orig_start)
            && text.is_char_boundary(orig_end)
        {
            ranges.push(SearchMatchRange {
                start: orig_start,
                end: orig_end,
                match_key: format!("{key_prefix}:{occurrence}"),
            });
            occurrence += 1;
        }
        search_from = match_end;
    }

    ranges
}

/// 将「语法 Token」「行内词级差异」「搜索命中区间」在 UTF-8 字节坐标上无损切分融合
pub fn compose_decorated_runs(
    text: &str,
    language: SyntaxLanguage,
    inline_segments: Option<&[InlineSegment]>,
    search_ranges: Option<&[SearchMatchRange]>,
    active_match_key: Option<&str>,
) -> Vec<DecoratedRun> {
    if text.is_empty() {
        return Vec::new();
    }

    let syntax_tokens = tokenize_line(text, language);
    let has_inline = inline_segments.is_some_and(|s| !s.is_empty());
    let has_search = search_ranges.is_some_and(|s| !s.is_empty());

    // 快速路径：无行内差异也无搜索命中时直接映射语法 Token
    if !has_inline && !has_search {
        return syntax_tokens
            .into_iter()
            .map(|t| DecoratedRun {
                text: t.text,
                token_type: t.token_type,
                inline_changed: false,
                match_key: None,
                is_active_match: false,
            })
            .collect();
    }

    let text_len = text.len();
    let mut cuts = Vec::new();
    cuts.push(0);
    cuts.push(text_len);

    let mut syntax_spans = Vec::with_capacity(syntax_tokens.len());
    let mut pos = 0usize;
    for t in syntax_tokens {
        let end = (pos + t.text.len()).min(text_len);
        if end > pos && text.is_char_boundary(pos) && text.is_char_boundary(end) {
            syntax_spans.push((pos, end, t.token_type));
            cuts.push(pos);
            cuts.push(end);
        }
        pos = end;
    }

    let mut inline_spans = Vec::new();
    if let Some(segments) = inline_segments {
        let mut ipos = 0usize;
        for seg in segments {
            let end = (ipos + seg.text.len()).min(text_len);
            if end > ipos && text.is_char_boundary(ipos) && text.is_char_boundary(end) {
                inline_spans.push((ipos, end, seg.changed));
                cuts.push(ipos);
                cuts.push(end);
            }
            ipos = end;
        }
    }

    let mut valid_search = Vec::new();
    if let Some(ranges) = search_ranges {
        for r in ranges {
            if r.start < r.end
                && r.end <= text_len
                && text.is_char_boundary(r.start)
                && text.is_char_boundary(r.end)
            {
                cuts.push(r.start);
                cuts.push(r.end);
                valid_search.push(r);
            }
        }
    }

    cuts.sort_unstable();
    cuts.dedup();

    let mut runs = Vec::with_capacity(cuts.len().saturating_sub(1));
    let mut s_idx = 0usize;
    let mut i_idx = 0usize;
    let mut m_idx = 0usize;

    for pair in cuts.windows(2) {
        let seg_start = pair[0];
        let seg_end = pair[1];
        if seg_end <= seg_start {
            continue;
        }

        while s_idx < syntax_spans.len() && syntax_spans[s_idx].1 <= seg_start {
            s_idx += 1;
        }
        while i_idx < inline_spans.len() && inline_spans[i_idx].1 <= seg_start {
            i_idx += 1;
        }
        while m_idx < valid_search.len() && valid_search[m_idx].end <= seg_start {
            m_idx += 1;
        }

        let token_type = if s_idx < syntax_spans.len() && syntax_spans[s_idx].0 <= seg_start {
            syntax_spans[s_idx].2
        } else {
            SyntaxTokenType::Plain
        };

        let inline_changed = if i_idx < inline_spans.len() && inline_spans[i_idx].0 <= seg_start {
            inline_spans[i_idx].2
        } else {
            false
        };

        let hit = if m_idx < valid_search.len() && valid_search[m_idx].start <= seg_start {
            Some(valid_search[m_idx])
        } else {
            None
        };

        let match_key = hit.map(|h| h.match_key.clone());
        let is_active_match = hit.is_some_and(|h| active_match_key == Some(h.match_key.as_str()));

        runs.push(DecoratedRun {
            text: text[seg_start..seg_end].to_string(),
            token_type,
            inline_changed,
            match_key,
            is_active_match,
        });
    }

    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_language() {
        assert_eq!(detect_language(Some("src/main.rs")), SyntaxLanguage::Rust);
        assert_eq!(detect_language(Some("Dockerfile")), SyntaxLanguage::Shell);
        assert_eq!(detect_language(Some("Cargo.lock")), SyntaxLanguage::Toml);
        assert_eq!(detect_language(Some("a\\b\\app.tsx")), SyntaxLanguage::TypeScript);
        assert_eq!(detect_language(Some(".gitignore")), SyntaxLanguage::Plain);
        assert_eq!(detect_language(None), SyntaxLanguage::Plain);
    }

    #[test]
    fn test_rust_lifetime_char_and_macro() {
        let tokens = tokenize_line("fn foo<'a>(c: char) { let x = 'z'; println!(\"hi\"); }", SyntaxLanguage::Rust);
        assert!(tokens.iter().any(|t| t.text == "fn" && t.token_type == SyntaxTokenType::Keyword));
        assert!(tokens.iter().any(|t| t.text == "'a" && t.token_type == SyntaxTokenType::Type));
        assert!(tokens.iter().any(|t| t.text == "'z'" && t.token_type == SyntaxTokenType::String));
        assert!(tokens.iter().any(|t| t.text == "println!" && t.token_type == SyntaxTokenType::Type));
        assert!(tokens.iter().any(|t| t.text == "\"hi\"" && t.token_type == SyntaxTokenType::String));
    }

    #[test]
    fn test_json_and_sql_and_markdown() {
        let json = tokenize_line(r#"{"name": "shunt", "count": 42, "ok": true}"#, SyntaxLanguage::Json);
        assert!(json.iter().any(|t| t.text == "\"name\"" && t.token_type == SyntaxTokenType::Property));
        assert!(json.iter().any(|t| t.text == "\"shunt\"" && t.token_type == SyntaxTokenType::String));
        assert!(json.iter().any(|t| t.text == "42" && t.token_type == SyntaxTokenType::Number));
        assert!(json.iter().any(|t| t.text == "true" && t.token_type == SyntaxTokenType::Keyword));

        let sql = tokenize_line("select id from users -- 注释", SyntaxLanguage::Sql);
        assert!(sql.iter().any(|t| t.text == "select" && t.token_type == SyntaxTokenType::Keyword));
        assert!(sql.iter().any(|t| t.text == "-- 注释" && t.token_type == SyntaxTokenType::Comment));

        let md = tokenize_line("## 标题", SyntaxLanguage::Markdown);
        assert_eq!(md.len(), 1);
        assert_eq!(md[0].token_type, SyntaxTokenType::Keyword);
    }

    #[test]
    fn test_search_unicode_case_folding_safe() {
        // 'İ' (U+0130, 2 字节) 小写折叠为 "i\u{307}" (3 字节)，验证前缀长度变化后仍能精准切片且不 panic
        let text = "İstanbul 中文 Foo İstanbul FOO";
        let foo_ranges = find_line_search_ranges(text, "foo", false, "l0");
        assert_eq!(foo_ranges.len(), 2);
        assert_eq!(&text[foo_ranges[0].start..foo_ranges[0].end], "Foo");
        assert_eq!(&text[foo_ranges[1].start..foo_ranges[1].end], "FOO");
        assert_eq!(foo_ranges[0].match_key, "l0:0");
        assert_eq!(foo_ranges[1].match_key, "l0:1");

        let ist_ranges = find_line_search_ranges(text, "İSTANBUL", false, "l1");
        assert_eq!(ist_ranges.len(), 2);
        assert_eq!(&text[ist_ranges[0].start..ist_ranges[0].end], "İstanbul");
        assert_eq!(&text[ist_ranges[1].start..ist_ranges[1].end], "İstanbul");

        // 含中文非重叠搜索
        let cjk = "提交提交提交";
        let cjk_ranges = find_line_search_ranges(cjk, "提交提交", false, "c");
        assert_eq!(cjk_ranges.len(), 1);
        assert_eq!(&cjk[cjk_ranges[0].start..cjk_ranges[0].end], "提交提交");
    }

    #[test]
    fn test_compose_decorated_runs_merges_three_layers() {
        let text = "let value = 123;";
        let inline = vec![
            InlineSegment { text: "let value = ".into(), changed: false },
            InlineSegment { text: "123".into(), changed: true },
            InlineSegment { text: ";".into(), changed: false },
        ];
        let search = find_line_search_ranges(text, "VAL", false, "h0:l0");
        let runs = compose_decorated_runs(
            text,
            SyntaxLanguage::Rust,
            Some(&inline),
            Some(&search),
            Some("h0:l0:0"),
        );

        let rebuilt: String = runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(rebuilt, text);
        assert!(runs.iter().any(|r| r.text == "let" && r.token_type == SyntaxTokenType::Keyword));
        assert!(runs.iter().any(|r| r.text == "val" && r.is_active_match && r.match_key.as_deref() == Some("h0:l0:0")));
        assert!(runs.iter().any(|r| r.text == "123" && r.inline_changed && r.token_type == SyntaxTokenType::Number));
    }

    #[test]
    fn test_long_line_highlight_guard() {
        let long = format!("fn {}", "a".repeat(MAX_HIGHLIGHT_LINE_LENGTH + 5));
        let tokens = tokenize_line(&long, SyntaxLanguage::Rust);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].token_type, SyntaxTokenType::Plain);
    }

    #[test]
    fn test_escape_multibyte_in_string() {
        let line = r#"let s = "\中";"#;
        let tokens = tokenize_line(line, SyntaxLanguage::Rust);
        assert!(tokens.iter().any(|t| t.text == "\"\\中\"" && t.token_type == SyntaxTokenType::String));
    }
}
