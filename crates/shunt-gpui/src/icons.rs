//! Shunt 图标与静态资源统一入口
//!
//! - 默认组合 [`gpui_kit_assets::AllAssets`]（包含完整 1830 个 Lucide SVG 图标）
//!   与 `crates/shunt-gpui/assets/` 中的品牌 PNG 图标（通过 `include_bytes!` 静态内嵌）。
//! - 注意：默认组件资源 [`gpui_kit_assets::Assets`] 仅包含基础控件图标，**缺失**
//!   `git-branch`、`git-commit-horizontal`、`git-merge`、`tag`、`archive`、`cloud-download`、
//!   `trash`、`file-code`、`rotate-ccw`、`columns-2`、`rows-2`、`text-wrap` 等关键图标。
//!   因此本应用统一采用 [`AppAssets`]（封装 `AllAssets` + 品牌资源）。

use std::borrow::Cow;

use gpui::{AssetSource, Img, Result, SharedString, img};
use gpui_component::Icon;
use gpui_kit_assets::{AllAssets, IconName};

/// 品牌大图标（`icon.png`，嵌入式资源路径）
pub const BRAND_ICON_PATH: &str = "app/icon.png";
/// 品牌小图标（`favicon-32.png`，嵌入式资源路径）
pub const BRAND_FAVICON_PATH: &str = "app/favicon-32.png";
/// 品牌高清圆角图标（`apple-touch-icon.png`，嵌入式资源路径）
pub const BRAND_TOUCH_ICON_PATH: &str = "app/apple-touch-icon.png";

const BRAND_ICON_BYTES: &[u8] = include_bytes!("../assets/icon.png");
const BRAND_FAVICON_BYTES: &[u8] = include_bytes!("../assets/favicon-32.png");
const BRAND_TOUCH_ICON_BYTES: &[u8] = include_bytes!("../assets/apple-touch-icon.png");

/// 组合应用品牌 PNG 资源与 `gpui-kit-assets` 完整 Lucide SVG 图标库的 [`AssetSource`]
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            "" => Ok(None),
            BRAND_ICON_PATH => Ok(Some(Cow::Borrowed(BRAND_ICON_BYTES))),
            BRAND_FAVICON_PATH => Ok(Some(Cow::Borrowed(BRAND_FAVICON_BYTES))),
            BRAND_TOUCH_ICON_PATH => Ok(Some(Cow::Borrowed(BRAND_TOUCH_ICON_BYTES))),
            _ => AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = AllAssets.list(path)?;
        for extra in [BRAND_ICON_PATH, BRAND_FAVICON_PATH, BRAND_TOUCH_ICON_PATH] {
            if extra.starts_with(path) {
                items.push(extra.into());
            }
        }
        Ok(items)
    }
}

/// 构造应用资源源（传入 `gpui_platform::application().with_assets(icons::app_assets())`）
#[inline]
pub fn app_assets() -> AppAssets {
    AppAssets
}

/// 通过 `gpui_kit_assets::IconName` 构建 `gpui_component::Icon`
#[inline]
pub fn icon(name: IconName) -> Icon {
    Icon::new(name)
}

/// 加载品牌主图标 `<img>` 元素（默认对应 `icon.png`）
#[inline]
pub fn brand_icon() -> Img {
    img(BRAND_ICON_PATH)
}

/// 加载品牌小图标 `<img>` 元素（默认对应 `favicon-32.png`）
#[inline]
pub fn brand_icon_small() -> Img {
    img(BRAND_FAVICON_PATH)
}

/// Shunt 语义化图标常量（全部核对自 `gpui_kit_assets 1.0.0` 生成的 `IconName` 枚举）
///
/// 特别说明与旧版 Lucide（React 前端）名称的差异映射：
/// - `GitCommit` -> `GitCommitHorizontal`
/// - `Trash2` -> `Trash`
/// - `AlertTriangle` -> `TriangleAlert`
/// - `AlertCircle` -> `CircleAlert`
/// - `CheckCircle2` -> `CircleCheckBig`
/// - `Loader2` -> `LoaderCircle`
/// - `Columns` -> `Columns2`
/// - `Rows` -> `Rows2`
/// - `WrapText` -> `TextWrap`
/// - `Edit` / `Edit3` -> `Pencil` / `PenLine`
/// - `MoreHorizontal` -> `Ellipsis`
/// - `Filter` -> `Funnel`
/// - `History` -> `RotateCcwClock`
/// - `FileWarning` -> `FileExclamationPoint`
/// - `FileJson` -> `FileBraces`
/// - `FileEdit` -> `FilePen`
/// - `FileCode2` -> `FileCodeCorner`
/// - `Code2` -> `CodeXml`
pub mod semantic {
    use gpui_kit_assets::IconName;

    // Git 核心语义
    pub const GIT_BRANCH: IconName = IconName::GitBranch;
    pub const GIT_BRANCH_PLUS: IconName = IconName::GitBranchPlus;
    pub const GIT_COMMIT: IconName = IconName::GitCommitHorizontal;
    pub const GIT_GRAPH: IconName = IconName::GitGraph;
    pub const GIT_MERGE: IconName = IconName::GitMerge;
    pub const GIT_PULL_REQUEST: IconName = IconName::GitPullRequest;
    pub const GIT_COMPARE: IconName = IconName::GitCompare;
    pub const GIT_FORK: IconName = IconName::GitFork;
    pub const TAG: IconName = IconName::Tag;
    pub const TAGS: IconName = IconName::Tags;
    pub const ARCHIVE: IconName = IconName::Archive;
    pub const ARCHIVE_RESTORE: IconName = IconName::ArchiveRestore;
    pub const HISTORY: IconName = IconName::RotateCcwClock;

    // 远端同步与方向
    pub const FETCH: IconName = IconName::CloudDownload;
    pub const CLOUD_UPLOAD: IconName = IconName::CloudUpload;
    pub const PULL: IconName = IconName::ArrowDownToLine;
    pub const PUSH: IconName = IconName::ArrowUpFromLine;
    pub const ARROW_UP: IconName = IconName::ArrowUp;
    pub const ARROW_DOWN: IconName = IconName::ArrowDown;
    pub const ARROW_RIGHT: IconName = IconName::ArrowRight;
    pub const ARROW_UP_RIGHT: IconName = IconName::ArrowUpRight;
    pub const CORNER_DOWN_RIGHT: IconName = IconName::CornerDownRight;
    pub const UPLOAD: IconName = IconName::Upload;
    pub const DOWNLOAD: IconName = IconName::Download;
    pub const GLOBE: IconName = IconName::Globe;
    pub const RADIO: IconName = IconName::Radio;

    // 通用操作
    pub const REFRESH: IconName = IconName::RefreshCw;
    pub const PLUS: IconName = IconName::Plus;
    pub const MINUS: IconName = IconName::Minus;
    pub const TRASH: IconName = IconName::Trash;
    pub const CHECK: IconName = IconName::Check;
    pub const CHECK_ALL: IconName = IconName::CheckCheck;
    pub const CLOSE: IconName = IconName::X;
    pub const SEARCH: IconName = IconName::Search;
    pub const COPY: IconName = IconName::Copy;
    pub const ROTATE_CCW: IconName = IconName::RotateCcw;
    pub const UNDO: IconName = IconName::Undo2;
    pub const EDIT: IconName = IconName::Pencil;
    pub const EDIT_LINE: IconName = IconName::PenLine;
    pub const SAVE: IconName = IconName::Save;
    pub const PLAY: IconName = IconName::Play;
    pub const MORE_HORIZONTAL: IconName = IconName::Ellipsis;
    pub const FILTER: IconName = IconName::Funnel;
    pub const BAN: IconName = IconName::Ban;
    pub const EXTERNAL_LINK: IconName = IconName::ExternalLink;
    pub const CROSSHAIR: IconName = IconName::Crosshair;
    pub const ROCKET: IconName = IconName::Rocket;
    pub const SPARKLES: IconName = IconName::Sparkles;

    // 折叠与布局
    pub const CHEVRON_RIGHT: IconName = IconName::ChevronRight;
    pub const CHEVRON_DOWN: IconName = IconName::ChevronDown;
    pub const CHEVRON_UP: IconName = IconName::ChevronUp;
    pub const CHEVRONS_UP_DOWN: IconName = IconName::ChevronsUpDown;
    pub const CHEVRONS_DOWN_UP: IconName = IconName::ChevronsDownUp;
    pub const SIDEBAR_CLOSE: IconName = IconName::PanelLeftClose;
    pub const SIDEBAR_OPEN: IconName = IconName::PanelLeftOpen;
    pub const PANEL_BOTTOM: IconName = IconName::PanelBottom;
    pub const PANEL_BOTTOM_CLOSE: IconName = IconName::PanelBottomClose;
    pub const VIEW_SPLIT: IconName = IconName::Columns2;
    pub const VIEW_UNIFIED: IconName = IconName::Rows2;
    pub const VIEW_TREE: IconName = IconName::ListTree;
    pub const VIEW_LIST: IconName = IconName::List;
    pub const WRAP_TEXT: IconName = IconName::TextWrap;

    // 文件与文件夹
    pub const FOLDER: IconName = IconName::Folder;
    pub const FOLDER_OPEN: IconName = IconName::FolderOpen;
    pub const FOLDER_SEARCH: IconName = IconName::FolderSearch;
    pub const FOLDER_TREE: IconName = IconName::FolderTree;
    pub const FOLDER_GIT: IconName = IconName::FolderGit2;
    pub const FILE: IconName = IconName::File;
    pub const FILE_CODE: IconName = IconName::FileCode;
    pub const FILE_CODE_ALT: IconName = IconName::FileCodeCorner;
    pub const FILE_TEXT: IconName = IconName::FileText;
    pub const FILE_DIFF: IconName = IconName::FileDiff;
    pub const FILE_EDIT: IconName = IconName::FilePen;
    pub const FILE_JSON: IconName = IconName::FileBraces;
    pub const FILE_IMAGE: IconName = IconName::FileImage;
    pub const FILE_TYPE: IconName = IconName::FileType;
    pub const FILE_WARNING: IconName = IconName::FileExclamationPoint;
    pub const BINARY: IconName = IconName::Binary;
    pub const CODE: IconName = IconName::CodeXml;

    // 状态、主题与元数据
    pub const SUN: IconName = IconName::Sun;
    pub const MOON: IconName = IconName::Moon;
    pub const ALERT_TRIANGLE: IconName = IconName::TriangleAlert;
    pub const ALERT_CIRCLE: IconName = IconName::CircleAlert;
    pub const CHECK_CIRCLE: IconName = IconName::CircleCheckBig;
    pub const CIRCLE_DOT: IconName = IconName::CircleDot;
    pub const INFO: IconName = IconName::Info;
    pub const LOADER: IconName = IconName::Loader;
    pub const LOADER_SPIN: IconName = IconName::LoaderCircle;
    pub const EYE: IconName = IconName::Eye;
    pub const SETTINGS: IconName = IconName::Settings;
    pub const KEYBOARD: IconName = IconName::Keyboard;
    pub const SPACE: IconName = IconName::Space;
    pub const USER: IconName = IconName::User;
    pub const CLOCK: IconName = IconName::Clock;
}
