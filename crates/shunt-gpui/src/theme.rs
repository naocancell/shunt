//! 双主题语义设计令牌与 Windows 字体探测（1:1 映射自 `src/index.css` 与迁移规格书第 1 章）

use crate::utils::file_tree::split_file_path;
use crate::utils::syntax_highlight::SyntaxTokenType;
use gpui::{App, Hsla, Rgba, font, px};
use gpui_component::{Theme, ThemeMode};
use serde::{Deserialize, Serialize};

// ============================================================================
// 全局尺寸、行高、字号与圆角常量
// ============================================================================

pub const HEADER_HEIGHT: f32 = 44.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const GRAPH_TOOLBAR_HEIGHT: f32 = 40.0;
pub const GRAPH_HEADER_HEIGHT: f32 = 24.0;
pub const GRAPH_ROW_HEIGHT: f32 = 30.0;
pub const GRAPH_FOOTER_HEIGHT: f32 = 34.0;
pub const DETAIL_TOOLBAR_HEIGHT: f32 = 32.0;
pub const SCM_SECTION_HEIGHT: f32 = 26.0;
pub const TREE_ROW_HEIGHT: f32 = 26.0;
pub const SIDEBAR_ROW_HEIGHT: f32 = 26.0;
pub const DIFF_ROW_HEIGHT: f32 = 22.0;

pub const FONT_SIZE_BASE: f32 = 13.0;
pub const FONT_SIZE_DIFF: f32 = 12.5;
pub const FONT_SIZE_GRAPH: f32 = 12.5;
pub const FONT_SIZE_SM: f32 = 12.0;
pub const FONT_SIZE_XS: f32 = 11.0;
pub const FONT_SIZE_BADGE: f32 = 10.5;
pub const FONT_SIZE_MICRO: f32 = 10.0;
pub const FONT_SIZE_MODAL_TITLE: f32 = 14.0;
pub const FONT_SIZE_WELCOME_TITLE: f32 = 20.0;
pub const MONO_FONT_SIZE: f32 = 12.0;

pub const SCROLLBAR_SIZE: f32 = 9.0;
pub const RADIUS_INLINE: f32 = 2.0;
pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_LG: f32 = 8.0;
pub const RADIUS_XL: f32 = 12.0;
pub const RADIUS_FULL: f32 = 9999.0;

// ============================================================================
// 主题模式与语义色板
// ============================================================================

/// 应用主题模式（默认 `Dark`：VS Code Dark Modern）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppThemeMode {
    #[default]
    Dark,
    Light,
}

impl AppThemeMode {
    /// 是否为暗色主题
    pub fn is_dark(self) -> bool {
        self == Self::Dark
    }

    /// 切换明暗主题
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// 转换为 `gpui_component::ThemeMode`
    pub fn to_theme_mode(self) -> ThemeMode {
        match self {
            Self::Dark => ThemeMode::Dark,
            Self::Light => ThemeMode::Light,
        }
    }
}

/// 全量应用语义色板（精确对应 `src/index.css` 与 `GPUI_MIGRATION_SPEC.md` 第 1 章）
#[derive(Debug, Clone, Copy)]
pub struct GitPalette {
    pub bg: Hsla,
    pub panel: Hsla,
    pub overlay: Hsla,
    pub elevated: Hsla,
    pub border: Hsla,
    pub border_muted: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub accent_em: Hsla,
    pub select: Hsla,
    pub select_hover: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_active: Hsla,
    pub added: Hsla,
    pub added_bg: Hsla,
    pub added_bg_em: Hsla,
    pub deleted: Hsla,
    pub deleted_bg: Hsla,
    pub deleted_bg_em: Hsla,
    pub modified: Hsla,
    pub modified_bg: Hsla,
    pub renamed: Hsla,
    pub renamed_bg: Hsla,
    pub conflict: Hsla,
    pub conflict_bg: Hsla,
    pub canvas_bg: Hsla,
    pub lanes: [Hsla; 8],
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hover: Hsla,
    pub selection_bg: Hsla,
    pub inline_del_bg: Hsla,
    pub inline_add_bg: Hsla,
    pub search_hit_bg: Hsla,
    pub search_active_bg: Hsla,
    pub search_active_fg: Hsla,
    pub search_active_border: Hsla,
    pub split_stripe_bg: Hsla,
}

#[inline]
fn rgb_c(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

#[inline]
fn rgba_c(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
    .into()
}

/// 获取指定主题模式对应的完整语义色板
pub fn palette(mode: AppThemeMode) -> GitPalette {
    match mode {
        AppThemeMode::Dark => GitPalette {
            bg: rgb_c(0x181818),
            panel: rgb_c(0x1F1F1F),
            overlay: rgb_c(0x252526),
            elevated: rgb_c(0x2B2B2D),
            border: rgb_c(0x2E2E30),
            border_muted: rgb_c(0x252528),
            hover: rgb_c(0x2A2D2E),
            active: rgb_c(0x37373D),
            text: rgb_c(0xE2E6EB),
            muted: rgb_c(0x9BA1AA),
            faint: rgb_c(0x686E78),
            accent: rgb_c(0x4DAAFC),
            accent_em: rgb_c(0x0078D4),
            select: rgba_c(0, 120, 212, 0.20),
            select_hover: rgba_c(0, 120, 212, 0.28),
            primary: rgb_c(0x238636),
            primary_hover: rgb_c(0x2EA043),
            primary_active: rgb_c(0x2C974B),
            added: rgb_c(0x73C991),
            added_bg: rgba_c(46, 160, 67, 0.14),
            added_bg_em: rgba_c(46, 160, 67, 0.28),
            deleted: rgb_c(0xF14C4C),
            deleted_bg: rgba_c(241, 76, 76, 0.14),
            deleted_bg_em: rgba_c(241, 76, 76, 0.28),
            modified: rgb_c(0xE2C08D),
            modified_bg: rgba_c(226, 192, 141, 0.15),
            renamed: rgb_c(0xB180D7),
            renamed_bg: rgba_c(177, 128, 215, 0.16),
            conflict: rgb_c(0xF46060),
            conflict_bg: rgba_c(244, 96, 96, 0.18),
            canvas_bg: rgb_c(0x181818),
            lanes: [
                rgb_c(0x4DAAFC),
                rgb_c(0x73C991),
                rgb_c(0xE2C08D),
                rgb_c(0xF778BA),
                rgb_c(0xB180D7),
                rgb_c(0xF0883E),
                rgb_c(0x39C5CF),
                rgb_c(0xF14C4C),
            ],
            scrollbar_thumb: rgba_c(121, 121, 121, 0.38),
            scrollbar_thumb_hover: rgba_c(145, 145, 145, 0.58),
            selection_bg: rgba_c(0, 120, 212, 0.35),
            inline_del_bg: rgba_c(241, 76, 76, 0.35),
            inline_add_bg: rgba_c(115, 201, 145, 0.35),
            search_hit_bg: rgba_c(251, 191, 36, 0.30),
            search_active_bg: rgb_c(0xFBBF24),
            search_active_fg: rgb_c(0x020617),
            search_active_border: rgba_c(245, 158, 11, 0.80),
            split_stripe_bg: rgba_c(46, 46, 48, 0.22),
        },
        AppThemeMode::Light => GitPalette {
            bg: rgb_c(0xFFFFFF),
            panel: rgb_c(0xF6F8FA),
            overlay: rgb_c(0xFFFFFF),
            elevated: rgb_c(0xF0F3F6),
            border: rgb_c(0xD0D7DE),
            border_muted: rgb_c(0xE5E9EE),
            hover: rgb_c(0xEAEEF2),
            active: rgb_c(0xDCE3EB),
            text: rgb_c(0x1F2328),
            muted: rgb_c(0x59636E),
            faint: rgb_c(0x8A949E),
            accent: rgb_c(0x0969DA),
            accent_em: rgb_c(0x0078D4),
            select: rgba_c(0, 120, 212, 0.12),
            select_hover: rgba_c(0, 120, 212, 0.18),
            primary: rgb_c(0x1A7F37),
            primary_hover: rgb_c(0x166C2E),
            primary_active: rgb_c(0x135E28),
            added: rgb_c(0x1A7F37),
            added_bg: rgba_c(46, 160, 67, 0.12),
            added_bg_em: rgba_c(46, 160, 67, 0.24),
            deleted: rgb_c(0xCF222E),
            deleted_bg: rgba_c(207, 34, 46, 0.10),
            deleted_bg_em: rgba_c(207, 34, 46, 0.20),
            modified: rgb_c(0x9A6700),
            modified_bg: rgba_c(154, 103, 0, 0.12),
            renamed: rgb_c(0x8250DF),
            renamed_bg: rgba_c(130, 80, 223, 0.12),
            conflict: rgb_c(0xD1242F),
            conflict_bg: rgba_c(209, 36, 47, 0.14),
            canvas_bg: rgb_c(0xFFFFFF),
            lanes: [
                rgb_c(0x0969DA),
                rgb_c(0x1A7F37),
                rgb_c(0xBF8700),
                rgb_c(0xBF3989),
                rgb_c(0x8250DF),
                rgb_c(0xBC4C00),
                rgb_c(0x0E8A8A),
                rgb_c(0xCF222E),
            ],
            scrollbar_thumb: rgba_c(100, 112, 125, 0.35),
            scrollbar_thumb_hover: rgba_c(100, 112, 125, 0.55),
            selection_bg: rgba_c(0, 120, 212, 0.35),
            inline_del_bg: rgba_c(207, 34, 46, 0.30),
            inline_add_bg: rgba_c(26, 127, 55, 0.30),
            search_hit_bg: rgba_c(252, 211, 77, 0.45),
            search_active_bg: rgba_c(251, 191, 36, 0.90),
            search_active_fg: rgb_c(0x020617),
            search_active_border: rgba_c(245, 158, 11, 0.80),
            split_stripe_bg: rgba_c(208, 215, 222, 0.22),
        },
    }
}

/// 获取指定主题与语法 Token 对应的前景色
pub fn syntax_color(mode: AppThemeMode, token: SyntaxTokenType) -> Hsla {
    let p = palette(mode);
    match (mode, token) {
        (_, SyntaxTokenType::Plain) => p.text,
        (AppThemeMode::Dark, SyntaxTokenType::Comment) => rgb_c(0x6A9955),
        (AppThemeMode::Light, SyntaxTokenType::Comment) => rgba_c(4, 120, 87, 0.80),
        (AppThemeMode::Dark, SyntaxTokenType::String) => rgb_c(0xCE9178),
        (AppThemeMode::Light, SyntaxTokenType::String) => rgb_c(0xB45309),
        (AppThemeMode::Dark, SyntaxTokenType::Keyword) => rgb_c(0xC586C0),
        (AppThemeMode::Light, SyntaxTokenType::Keyword) => rgb_c(0x7E22CE),
        (AppThemeMode::Dark, SyntaxTokenType::Number) => rgb_c(0xB5CEA8),
        (AppThemeMode::Light, SyntaxTokenType::Number) => rgb_c(0x0F766E),
        (AppThemeMode::Dark, SyntaxTokenType::Type) => rgb_c(0x4EC9B0),
        (AppThemeMode::Light, SyntaxTokenType::Type) => rgb_c(0x0E7490),
        (AppThemeMode::Dark, SyntaxTokenType::Property) => rgb_c(0x9CDCFE),
        (AppThemeMode::Light, SyntaxTokenType::Property) => rgb_c(0x0369A1),
        (_, SyntaxTokenType::Punctuation) => p.muted,
    }
}

/// 按作者名计算首字母头像 6 色色板下标（与 `CommitDetailPanel.tsx` 的 UTF-16 hash 一致）
pub fn avatar_color_index(seed: &str) -> usize {
    let trimmed = seed.trim();
    let effective = if trimmed.is_empty() { "?" } else { trimmed };
    let mut hash: u32 = 0;
    for code in effective.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(code));
    }
    (hash % 6) as usize
}

/// 计算作者首字母头像颜色三元组 `(bg, fg, border)`
pub fn avatar_colors(seed: &str) -> (Hsla, Hsla, Hsla) {
    match avatar_color_index(seed) {
        0 => (rgba_c(14, 165, 233, 0.20), rgb_c(0x38BDF8), rgba_c(14, 165, 233, 0.30)),
        1 => (rgba_c(16, 185, 129, 0.20), rgb_c(0x34D399), rgba_c(16, 185, 129, 0.30)),
        2 => (rgba_c(245, 158, 11, 0.20), rgb_c(0xFBBF24), rgba_c(245, 158, 11, 0.30)),
        3 => (rgba_c(139, 92, 246, 0.20), rgb_c(0xA78BFA), rgba_c(139, 92, 246, 0.30)),
        4 => (rgba_c(244, 63, 94, 0.20), rgb_c(0xFB7185), rgba_c(244, 63, 94, 0.30)),
        _ => (rgba_c(6, 182, 212, 0.20), rgb_c(0x22D3EE), rgba_c(6, 182, 212, 0.30)),
    }
}

/// 按文件扩展名返回文件树图标颜色（1:1 映射自 `FileTree.tsx`）
pub fn file_ext_color(path: &str, mode: AppThemeMode) -> Hsla {
    let p = palette(mode);
    let parts = split_file_path(path);
    match parts.ext.as_str() {
        "ts" | "tsx" => rgb_c(0x38BDF8),
        "js" | "jsx" | "mjs" | "cjs" => rgb_c(0xFBBF24),
        "rs" => rgb_c(0xFB923C),
        "json" | "lock" => rgb_c(0xFACC15),
        "css" | "scss" | "less" => rgb_c(0x818CF8),
        "html" | "svg" => rgb_c(0xFB7185),
        "md" | "txt" | "patch" | "toml" | "yaml" | "yml" | "env" => p.muted,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" => rgb_c(0x34D399),
        _ => p.faint,
    }
}

// ============================================================================
// 字体安全探测与主题同步
// ============================================================================

/// 在当前平台上安全探测已安装的 UI 字体与等宽字体（绝不对缺失字体 panic）
fn detect_installed_fonts(cx: &App) -> (Option<&'static str>, Option<&'static str>) {
    let text_system = cx.text_system();
    let missing = text_system.resolve_font(&font("shunt-nonexistent-font-probe"));

    let ui_candidates = [
        "Microsoft YaHei UI",
        "Microsoft YaHei",
        "Segoe UI",
        "Noto Sans SC",
        "PingFang SC",
    ];
    let mono_candidates = [
        "Cascadia Mono",
        "Cascadia Code",
        "JetBrains Mono",
        "Consolas",
        "Courier New",
    ];

    let ui_font = ui_candidates
        .into_iter()
        .find(|name| text_system.resolve_font(&font(*name)) != missing);
    let mono_font = mono_candidates
        .into_iter()
        .find(|name| text_system.resolve_font(&font(*name)) != missing);

    (ui_font, mono_font)
}

/// 探测并应用 Windows/跨平台中文字体与等宽字体配置到全局 `Theme`
pub fn configure_fonts(cx: &mut App) {
    let (ui_font, mono_font) = detect_installed_fonts(cx);
    Theme::update(cx, |theme| {
        if let Some(ui) = ui_font {
            theme.font_family = ui.into();
        }
        if let Some(mono) = mono_font {
            theme.mono_font_family = mono.into();
        }
        theme.font_size = px(FONT_SIZE_BASE);
        theme.mono_font_size = px(MONO_FONT_SIZE);
    });
}

/// 切换主题模式并将 `GitPalette` 与字体同步写入 `gpui_component::Theme`
///
/// 内部先调用 `Theme::change`（加载目标模式基础配置），再调用 `Theme::update`
/// 覆写语义色板与字体；`Theme::update` 会自动触发 `Theme::sync_base` 与窗口刷新。
pub fn apply_theme(mode: AppThemeMode, cx: &mut App) {
    let p = palette(mode);
    let (ui_font, mono_font) = detect_installed_fonts(cx);
    let white = rgb_c(0xFFFFFF);
    let transparent = rgba_c(0, 0, 0, 0.0);

    Theme::change(mode.to_theme_mode(), None, cx);
    Theme::update(cx, |theme| {
        if let Some(ui) = ui_font {
            theme.font_family = ui.into();
        }
        if let Some(mono) = mono_font {
            theme.mono_font_family = mono.into();
        }
        theme.font_size = px(FONT_SIZE_BASE);
        theme.mono_font_size = px(MONO_FONT_SIZE);
        theme.radius = px(RADIUS_MD);
        theme.radius_lg = px(RADIUS_LG);

        let c = &mut theme.colors;
        c.background = p.bg;
        c.foreground = p.text;
        c.border = p.border;
        c.input = p.border;
        c.ring = p.accent_em;
        c.caret = p.text;
        c.selection = p.selection_bg;

        c.accent = p.hover;
        c.accent_foreground = p.text;

        c.primary = p.primary;
        c.primary_hover = p.primary_hover;
        c.primary_active = p.primary_active;
        c.primary_foreground = white;

        c.secondary = p.elevated;
        c.secondary_hover = p.hover;
        c.secondary_active = p.active;
        c.secondary_foreground = p.text;

        c.button = p.elevated;
        c.button_hover = p.hover;
        c.button_active = p.active;
        c.button_foreground = p.text;

        c.button_primary = p.primary;
        c.button_primary_hover = p.primary_hover;
        c.button_primary_active = p.primary_active;
        c.button_primary_foreground = white;

        c.button_danger = p.deleted;
        c.button_danger_hover = p.conflict;
        c.button_danger_active = p.deleted;
        c.button_danger_foreground = white;

        c.muted = p.elevated;
        c.muted_foreground = p.muted;

        c.popover = p.overlay;
        c.popover_foreground = p.text;
        c.overlay = rgba_c(0, 0, 0, 0.55);

        c.danger = p.deleted;
        c.danger_hover = p.conflict;
        c.danger_active = p.deleted;
        c.danger_foreground = white;

        c.success = p.added;
        c.success_hover = p.primary_hover;
        c.success_active = p.primary_active;
        c.success_foreground = white;

        c.warning = p.modified;
        c.warning_hover = p.modified;
        c.warning_active = p.modified;
        c.warning_foreground = p.text;

        c.info = p.accent_em;
        c.info_hover = p.accent;
        c.info_active = p.accent_em;
        c.info_foreground = white;

        c.sidebar = p.panel;
        c.sidebar_border = p.border;
        c.sidebar_foreground = p.text;
        c.sidebar_accent = p.select;
        c.sidebar_accent_foreground = p.text;
        c.sidebar_primary = p.accent_em;
        c.sidebar_primary_foreground = white;

        c.list = p.bg;
        c.list_active = p.select;
        c.list_active_border = p.accent_em;
        c.list_hover = p.hover;
        c.list_even = p.panel;
        c.list_head = p.panel;

        c.title_bar = p.panel;
        c.title_bar_border = p.border;
        c.status_bar = p.panel;
        c.status_bar_border = p.border;

        c.scrollbar = transparent;
        c.scrollbar_thumb = p.scrollbar_thumb;
        c.scrollbar_thumb_hover = p.scrollbar_thumb_hover;

        c.drag_border = p.accent_em;
        c.drop_target = p.select;

        c.tab_bar = p.bg;
        c.tab_bar_segmented = p.bg;
        c.tab = transparent;
        c.tab_active = p.active;
        c.tab_active_foreground = p.text;
        c.tab_foreground = p.muted;

        c.link = p.accent;
        c.link_hover = p.accent_em;
        c.link_active = p.accent_em;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_avatar_colors_deterministic_and_range() {
        let idx_a = avatar_color_index("Alice");
        let idx_a2 = avatar_color_index("  Alice  ");
        assert_eq!(idx_a, idx_a2);
        assert!(idx_a < 6);
        assert_eq!(avatar_color_index(""), avatar_color_index("?"));

        let (bg, fg, border) = avatar_colors("ChenRui");
        assert!(bg.a > 0.19 && bg.a < 0.21);
        assert!(fg.a > 0.99);
        assert!(border.a > 0.29 && border.a < 0.31);
    }

    #[test]
    fn test_avatar_hash_matches_js_utf16_formula() {
        // 验证与 JS `(hash * 31 + charCode) >>> 0` 完全一致
        let name = "张";
        let mut expected: u32 = 0;
        for u in name.encode_utf16() {
            expected = expected.wrapping_mul(31).wrapping_add(u32::from(u));
        }
        assert_eq!(avatar_color_index(name), (expected % 6) as usize);
    }

    #[test]
    fn test_file_ext_color_and_syntax_color() {
        let dark = palette(AppThemeMode::Dark);
        assert_eq!(file_ext_color("src/main.rs", AppThemeMode::Dark), rgb_c(0xFB923C));
        assert_eq!(file_ext_color("README.md", AppThemeMode::Dark), dark.muted);
        assert_eq!(file_ext_color("unknown.xyz", AppThemeMode::Dark), dark.faint);
        assert_eq!(syntax_color(AppThemeMode::Dark, SyntaxTokenType::Plain), dark.text);
        assert_eq!(syntax_color(AppThemeMode::Light, SyntaxTokenType::Keyword), rgb_c(0x7E22CE));
    }

    #[test]
    fn test_theme_mode_toggle_and_serde() {
        assert_eq!(AppThemeMode::default(), AppThemeMode::Dark);
        assert_eq!(AppThemeMode::Dark.toggle(), AppThemeMode::Light);
        assert_eq!(AppThemeMode::Light.toggle(), AppThemeMode::Dark);
        assert_eq!(serde_json::to_string(&AppThemeMode::Light).unwrap(), "\"light\"");
        assert_eq!(serde_json::from_str::<AppThemeMode>("\"dark\"").unwrap(), AppThemeMode::Dark);
    }
}
