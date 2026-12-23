# GPUI & gpui-component API 速查笔记（Windows / rustc 1.100.0 实测）

> 本文档所有版本与 API 签名均直接核对自本机 Cargo 缓存源码（`C:\Users\WALLCE\.cargo\registry\src\rsproxy.cn-e3de039b2554c837\`），供后续 UI 迁移 worker 直接参照，避免盲猜旧版 API。

## 1. 锁定依赖版本与选型说明

```toml
gpui = "0.3.0"
gpui_platform = "0.3.0"
gpui-component = "1.0.0"
gpui-kit-assets = "1.0.0"
```

- **版本兼容矩阵核实结论**（来自 `rsproxy.cn` sparse index）：
  - `gpui-component 0.5.1` 依赖旧版 `gpui ^0.2.2` 与 `gpui-component-assets 0.5.1`，无法与 `gpui 0.3.0` 共存。
  - `gpui-component 0.6.0 ~ 0.9.1` 依赖 `gpui-pre` 分支包，非官方 `gpui`。
  - `gpui-component 1.0.0` 已正式对齐官方 `gpui == 0.3.0`、`gpui_platform == 0.3.0`（Windows / Linux）、`gpui-base ^1.0.0` 与 `gpui-kit-assets ^1.0.0`。
- **注意**：使用 `gpui 0.3.0` 时，必须同时引入 `gpui_platform = "0.3.0"` 以获取 `gpui_platform::application()` 入口。
- **图标资源**：`gpui-component 1.0.0` 不再使用 `gpui-component-assets`，改用 `gpui-kit-assets = "1.0.0"`（默认开启 `bundled` 特性）。
  - `gpui_kit_assets::Assets`：默认组件内置图标集合（体积较轻）。
  - `gpui_kit_assets::AllAssets`：完整 Lucide SVG 图标目录。
  - 若需额外加载 `crates/shunt-gpui/assets/` 下的应用图标（`icon.ico` / `icon.png` / `apple-touch-icon.png` / `favicon-32.png`），可实现自定义 `AssetSource` 组合 `Assets`。

## 2. 应用启动与主窗口骨架

```rust
use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;

fn main() {
    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets);
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);

        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.0), px(600.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Shunt".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.spawn(async move |cx| {
            cx.open_window(options, |window, cx| {
                let view = cx.new(|_| ShuntShell);
                // 必须用 Root 包裹根视图，否则 Dialog / Sheet / Notification / Popover 无法挂载
                cx.new(|cx| Root::new(view, window, cx))
            })
            .await // gpui 0.3.0 中 AsyncApp::open_window 返回 Task<Result<...>>，必须 .await
            .expect("创建 Shunt 主窗口失败");
        })
        .detach();
    });
}
```

- **要点**：`gpui_component::Root` 实际上从 `gpui_base::Root` 重导出，必须放在 `open_window` 的最外层。
- 若使用 `gpui_component::TitleBar` 做自绘标题栏，可结合 `window_border` / `TitlebarOptions::appears_transparent`。

## 3. 主题与 Windows 中文字体配置

- 读取当前主题：`use gpui_component::ActiveTheme; cx.theme()`（返回 `&Theme`）。
- 切换明暗模式：
  ```rust
  use gpui_component::{Theme, ThemeMode};
  Theme::change(ThemeMode::Dark, None, cx); // 或 ThemeMode::Light
  ```
- 修改主题色/字体：
  ```rust
  Theme::update(cx, |theme| {
      theme.font_family = "Microsoft YaHei UI".into();
      theme.mono_font_family = "Consolas".into();
      theme.font_size = px(13.0);
      theme.mono_font_size = px(12.0);
      // theme.colors.background = ...
  });
  ```
- **关键坑点**：
  1. `Theme::update(cx, ...)` 和 `Theme::change(...)` 会自动调用 `Theme::sync_base(cx)` 与 `cx.refresh_windows()`；若通过 `Theme::global_mut(cx)` 直接修改字段，**必须**手动调用 `Theme::sync_base(cx)` 再 `cx.refresh_windows()`，否则 `gpui-base` 管理的滚动条、分隔手柄等颜色不会更新。
  2. GPUI 对显式指定但系统未安装的字体 family 会直接 panic（`Font::fallbacks` 仅在主 family 加载后才生效）。`gpui-component` 只探测平台默认等宽字体（Windows 默认 `Consolas`，备选 `Cascadia Mono` / `Courier New`），**不探测**应用显式指定的字体。
  3. Windows 中文系统枚举字体名有时返回本地化名称（例如 `"微软雅黑"`），建议在初始化时使用 `cx.text_system().resolve_font(&font(...))` 检查或选用 Windows 通用预装名 `"Microsoft YaHei UI"` / `"Microsoft YaHei"`（并验证渲染）。

## 4. 文本输入组件（`gpui_component::input`）

`1.0.0` 已将单行、多行、代码编辑器拆分为三个独立类型（均从 `gpui_component::input` 导出）：

- **单行输入**：`InputState` + `Input`
  - 构造：`cx.new(|cx| InputState::new(window, cx).placeholder("...").clean_on_escape())`
  - 读写：`state.read(cx).value()`（返回 `SharedString`）、`state.update(cx, |s, cx| s.set_value("...", window, cx))`
  - 聚焦：`state.update(cx, |s, cx| s.focus(window, cx))` 或 `state.focus_handle(cx).focus(window, cx)`
- **多行自适应输入**（适合 `CommitBox`）：`TextareaState` + `Textarea`
  - 构造：`cx.new(|cx| TextareaState::new(window, cx).auto_grow(min_rows, max_rows).placeholder("..."))`
  - 也支持 `.rows(n)` 固定初始行数；组件侧 `Textarea::new(&state).h(...).bordered(...).disabled(...).readonly(...)`。
- **代码编辑器**：`EditorState` + `Editor`（支持语法高亮、诊断、折叠、搜索）。
- **常用事件**：`InputEvent`、`InputEditsEvent`（通过 `cx.subscribe(&input_state, |this, state, event, cx| ...)` 订阅）。
- **输入框聚焦检测**（用于全局快捷键规避）：`window.has_focused_input(cx)` / `window.focused_input(cx)`（来自 `WindowExt`）。

## 5. 可拖拽分栏（`gpui_component::resizable`）

```rust
use gpui_component::{h_resizable, v_resizable, resizable_panel, ResizablePanelEvent, ResizableState, resize_handle};

// 水平/垂直分栏组
h_resizable("main-split")
    .child(resizable_panel().size(px(260.)).size_range(px(180.)..px(480.)).child(sidebar))
    .child(resizable_panel().child(content))
```

- 独立手柄（如只控制侧栏宽度）：`resize_handle(id, Axis::Horizontal)`。
- 监听尺寸变化：`ResizableState` 发出 `ResizablePanelEvent`（可用于持久化侧栏宽度与分栏比例）。
- 已内置 Windows 兼容的 hover/active 指示条过渡效果。

## 6. 右键菜单与下拉菜单（`gpui_component::menu`）

- **右键菜单扩展**：`use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};`
  ```rust
  div()
      .id("unique-row-id") // 必须有稳定 ElementId，否则重渲染会丢失打开菜单状态
      .context_menu(move |menu: PopupMenu, window, cx| {
          menu.item(
              PopupMenuItem::new("切换分支")
                  .icon(IconName::GitBranch)
                  .on_click(|_ev, window, cx| { /* ... */ }),
          )
          .separator()
          .item(
              PopupMenuItem::new("强制删除")
                  .danger()
                  .on_click(|_ev, window, cx| { /* ... */ }),
          )
      })
  ```
- **键盘触发**：默认已绑定 `Shift+F10`（`ShowContextMenu` action）。
- **常用方法**：
  - `PopupMenu`: `.item(...)`、`.separator()`、`.label(...)`、`.submenu(...)`、`.menu(label, action)`、`.menu_with_icon(...)`
  - `PopupMenuItem`: `::new(label)`、`.icon(...)`、`.disabled(bool)`、`.checked(bool)`、`.danger()`、`.on_click(|ev, window, cx| ...)`
- **下拉菜单**：`DropdownMenu`（可用于仓库切换或操作菜单）。

## 7. 弹窗（Dialog / AlertDialog）与通知（Notification）

均通过 `use gpui_component::WindowExt;` 调用：

- **通用弹窗**：`window.open_dialog(cx, move |dialog, window, cx| dialog.title("...").child(...)) -> DialogId`
  - **重要契约**：`open_dialog` 的 `build` 闭包是**可重入的渲染闭包**，不是一次性构造函数！若弹窗内包含 `InputState` / `TextareaState` / 子视图，**必须**在调用 `open_dialog` 之前 `cx.new(...)` 创建并捕获句柄；否则每次重建都会丢失输入状态。
  - **初始聚焦**：`open_dialog` 会先聚焦对话框外壳；若要让输入框拿到初始焦点，需配合每次打开独立的 `Cell<bool>` 守卫，仅在首次执行闭包时 `.focus(window, cx)`。
  - 关闭：`window.close_dialog(cx)` / `window.close_dialog_by_id(id, cx)` / `window.close_all_dialogs(cx)` / `window.has_active_dialog(cx)`。
- **确认弹窗**：`window.open_alert_dialog(cx, |alert, window, cx| alert.title("...").description("...").show_cancel(true))`
  - 按钮定制：`DialogButtonProps::default().ok_text("...").ok_variant(ButtonVariant::Danger).cancel_text("...").show_cancel(true).on_ok(|ev, w, cx| true)`。
- **全局通知 Toast**：
  - `window.push_notification(Notification::info("..."), cx)`
  - 另有 `Notification::success(...)`、`Notification::warning(...)`、`Notification::error(...)`、`Notification::new().message(...)`。
  - 清理：`window.remove_notification::<T>(cx)` / `window.clear_notifications(cx)`。

## 8. 虚拟列表与自绘提交图谱

- **定高虚拟列表**（`gpui::uniform_list`）：
  ```rust
  uniform_list("id", item_count, |range: Range<usize>, window, cx| {
      range.map(|ix| /* row element */).collect()
  })
  ```
  - 最适合定高列表（文件列表、CommitGraph 行列表）。搭配 `UniformListScrollHandle` 控制滚动。
- **可变尺寸虚拟列表**（`gpui_component::{v_virtual_list, h_virtual_list, VirtualListScrollHandle}`）：
  ```rust
  v_virtual_list(cx.entity(), "id", item_sizes: Rc<Vec<Size<Pixels>>>, |this, range, window, cx| { ... })
      .track_scroll(&scroll_handle)
  ```
  - 行高不一致时使用（例如带展开内容的 Diff 或详情行）。
- **低层自绘 Canvas**（适合 `GraphCanvas` 贝塞尔连线与节点）：
  ```rust
  use gpui::{canvas, PathBuilder, point, px};
  canvas(
      move |bounds, _window, _cx| bounds,
      move |bounds, _, window, _cx| {
          let mut builder = PathBuilder::stroke(px(2.0));
          builder.move_to(point(x1, y1));
          builder.cubic_bezier_to(to, ctrl1, ctrl2);
          if let Ok(path) = builder.build() {
              window.paint_path(path, lane_color);
          }
      },
  )
  ```
  - 圆形/矩形节点可直接用 `window.paint_quad(...)` 或 `PathBuilder::fill()`。

## 9. 平台能力（文件选择 / 剪贴板 / 窗口激活 / 外部打开）

- **文件/目录选择对话框**：
  ```rust
  let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
      files: false,
      directories: true,
      multiple: false,
      prompt: Some("选择 Git 仓库文件夹".into()),
  });
  // 返回 oneshot::Receiver<Result<Option<Vec<PathBuf>>>>，可在 cx.spawn 内 `.await`
  ```
- **剪贴板**：
  - 写入：`cx.write_to_clipboard(gpui::ClipboardItem::new_string(text))`
  - 读取：`cx.read_from_clipboard()`（同步）或 `cx.read_from_clipboard_async()`（返回 `Task`）
- **在资源管理器显示 / 系统打开**：`cx.reveal_path(&path)`、`cx.open_with_system(&path)`
- **窗口激活（聚焦）监听**（用于静默刷新）：
  - `cx.observe_window_activation(window, |this, window, cx| { if window.is_window_active() { ... } })`（注意保存返回的 `Subscription`）。

## 10. 异步任务与 `shunt-core` 桥接

- `cx.spawn(async move |this, cx| { ... })` / `cx.spawn_in(window, async move |this, cx| { ... })`：在 UI 线程调度异步逻辑，返回值是 `Task<R>`（须 `.detach()` 或保存句柄，否则被 drop 会立即取消！）。
- `cx.background_executor().spawn(async move { ... })`：在后台线程池执行阻塞/CPU 密集操作（**推荐**用来直接调用 `shunt_core::git::*` 的同步函数，如 `get_status`、`get_commit_history`、`get_file_diff`、`stage_files` 等，避免阻塞 UI 渲染线程）。
- **Watcher 回调集成**：`shunt_core::watcher::WatcherState::watch(Arc::new(move |ev| { let _ = tx.send(ev); }), repo_path)`；通过 `tokio::sync::mpsc::unbounded_channel` 或 `async_channel` 传给 `cx.spawn` 消费，在 UI 线程触发防抖静默刷新。

## 11. 可复用内建模块提示

- `gpui_component::diff`：内置只读虚拟化 Diff / Conflict 展示模块（`Diff`, `DiffState`, `DiffFile`, `DiffConflict`），UI worker 可评估直接复用或按 `GPUI_MIGRATION_SPEC.md` 自绘实现 1:1 复刻。
- `gpui_component::scroll`：统一滚动条与 `ScrollableElement`（Windows 上默认按系统 `should_auto_hide_scrollbars` 自动切换 `Hover` / `Always` 模式）。
- `gpui_component::{alert, badge, button, checkbox, collapsible, dialog, empty, kbd, popover, select, separator, skeleton, spinner, status_bar, switch, tab, tag, tooltip, tree}`。

## 12. 已知 Windows 注意事项

1. **构建模式隐藏控制台**：release 构建需在 `src/main.rs` 顶部加 `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`（待正式 UI 完成后开启，方便 debug 阶段观察 stderr 日志）。
2. **首次编译耗时较长**：`gpui 0.3.0` + `gpui_platform_windows 0.3.0` + `harfrust`/`skrifa`/`resvg`/`accesskit_windows` 首次依赖较多；后续增量编译仅重编 `shunt-gpui`。
3. **滚动条行为**：`gpui-component` 在 Windows 上通过 `system_scrollbar_mode(auto_hide, is_windows=true)` 将自动隐藏映射为 `ScrollbarMode::Hover`、非自动隐藏映射为 `ScrollbarMode::Always`。
4. **字体缺失防崩溃**：见第 3 节，显式设置 `font_family` / `mono_font_family` 前需确保目标 Windows 机器一定安装了对应字体。
5. **文件路径规范**：`shunt-core` 返回的路径可能已归一化为正斜杠 `/` 且去掉 `\\?\` 前缀；传给 Windows 资源管理器 `reveal_path` 前按需转换。

## 13. 图标资源清单与 `Assets` vs `AllAssets` 选型（已核对 `gpui-kit-assets 1.0.0`）

- **选型结论**：**不要**仅使用默认的 `gpui_kit_assets::Assets`！
  - `Assets`（约 107 个图标，生成于 `default_assets.rs`）仅覆盖基础组件图标，**不包含** `git-branch`、`git-commit-horizontal`、`git-merge`、`tag`、`archive`、`cloud-download`、`cloud-upload`、`trash`、`file-code`、`rotate-ccw`、`columns-2`、`rows-2`、`text-wrap` 等关键 Git UI 图标；若直接渲染会显示空白。
  - `AllAssets`（完整 1830 个 Lucide SVG 图标）已涵盖本应用全部 UI 图标。
  - 本项目在 `crates/shunt-gpui/src/icons.rs` 提供 `AppAssets`（封装 `AllAssets` + `include_bytes!` 内嵌 `assets/{icon,favicon-32,apple-touch-icon}.png`）。主入口应改用：
    ```rust
    gpui_platform::application().with_assets(icons::app_assets())
    ```
  - 若未来 release 需要进一步瘦身，可用 `gpui_kit_assets::icon_assets!` 宏只嵌入 `icons::semantic` 列出的子集，并与 `gpui_kit_assets::Assets` 组合。
- **使用方式**：
  - `gpui_kit_assets::IconName` 已实现 `gpui_component::IconNamed` 与 `RenderOnce`，既可直接传入 `gpui_component::Icon::new(name)` / `PopupMenuItem::icon(name)` / `Button::icon(name)`，也可直接 `.child(icons::icon(icons::semantic::GIT_BRANCH))`。
  - **注意**：优先使用 `gpui_kit_assets::IconName`（完整枚举）而非 `gpui_component::IconName`（仅默认子集，会缺少 Git 图标变体）。
  - 品牌 PNG 图标：`icons::brand_icon()`（`"app/icon.png"`）与 `icons::brand_icon_small()`（`"app/favicon-32.png"`）。
- **与前端 `lucide-react` 名称差异及缺失替代清单**（均已实测核对）：

  | 前端 / 旧名 | `gpui_kit_assets::IconName` 实际名 | SVG 路径 |
  | --- | --- | --- |
  | `GitCommit` | `GitCommitHorizontal` | `icons/git-commit-horizontal.svg` |
  | `Trash2` | `Trash` | `icons/trash.svg` |
  | `AlertTriangle` | `TriangleAlert` | `icons/triangle-alert.svg` |
  | `AlertCircle` | `CircleAlert` | `icons/circle-alert.svg` |
  | `CheckCircle2` | `CircleCheckBig` | `icons/circle-check-big.svg` |
  | `Loader2` | `LoaderCircle` | `icons/loader-circle.svg` |
  | `Columns` | `Columns2` | `icons/columns-2.svg` |
  | `Rows` | `Rows2` | `icons/rows-2.svg` |
  | `WrapText` | `TextWrap` | `icons/text-wrap.svg` |
  | `Edit` / `Edit3` | `Pencil` / `PenLine` | `icons/pencil.svg` / `icons/pen-line.svg` |
  | `MoreHorizontal` | `Ellipsis` | `icons/ellipsis.svg` |
  | `Filter` | `Funnel` | `icons/funnel.svg` |
  | `History` | `RotateCcwClock` | `icons/rotate-ccw-clock.svg` |
  | `FileWarning` | `FileExclamationPoint` | `icons/file-exclamation-point.svg` |
  | `FileJson` | `FileBraces` | `icons/file-braces.svg` |
  | `FileEdit` | `FilePen` | `icons/file-pen.svg` |
  | `FileCode2` | `FileCodeCorner` | `icons/file-code-corner.svg` |
  | `Code2` | `CodeXml` | `icons/code-xml.svg` |

  > 注：其余如 `GitBranch`、`GitMerge`、`GitGraph`、`GitPullRequest`、`GitCompare`、`GitFork`、`Tag`、`Archive`、`ArchiveRestore`、`CloudDownload`、`CloudUpload`、`ArrowDownToLine`、`ArrowUpFromLine`、`RefreshCw`、`Plus`、`Minus`、`Check`、`CheckCheck`、`X`、`Search`、`ChevronRight/Down/Up`、`ChevronsUpDown/DownUp`、`Folder`、`FolderOpen`、`FolderSearch`、`FolderTree`、`FolderGit2`、`File`、`FileCode`、`FileText`、`FileDiff`、`FileImage`、`FileType`、`Binary`、`Sun`、`Moon`、`PanelLeftClose/Open`、`PanelBottom/Close`、`Copy`、`RotateCcw`、`Undo2`、`Radio`、`ExternalLink`、`Ban`、`Sparkles`、`Rocket`、`Crosshair`、`Keyboard`、`Space`、`User`、`Clock`、`Eye`、`Settings`、`Save`、`Play`、`List`、`ListTree`、`CircleDot`、`ArrowRight`、`ArrowUpRight`、`CornerDownRight`、`ArrowUp/Down`、`Upload` 均已在 `gpui_kit_assets::IconName` 中同名确认存在。
