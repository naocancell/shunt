# Shunt：纯 Rust 原生高性能本地 Git 桌面客户端

> 像铁路道岔变轨（Shunt）一样丝滑地切换分支、整理提交与解决冲突。

基于 **Rust + GPUI (`0.3.0`) + `gpui-component` (`1.0.0`) + `git2`** 构建的轻量、高速、零前端运行时的本地 Git 图形化管理工具。

---

## 核心技术栈

- **原生 UI 框架**: [`gpui`](https://gpui.rs) `0.3.0` + `gpui_platform` `0.3.0`（Windows Direct3D 11 硬件加速渲染）
- **桌面组件库**: `gpui-component` `1.0.0` + `gpui-kit-assets` `1.0.0`（内置完整 Lucide SVG 图标集）
- **核心 Git 引擎**: 纯 Rust [`git2`](https://docs.rs/git2) `0.20.4`（libgit2 内存级交互）+ Git CLI 超时可控回退协同
- **异步与监听**: `tokio`（核心异步封装 / 文件监听通道）+ GPUI `background_executor` + 轻量轮询防抖监听（无句柄锁定风险）
- **持久化**: `serde` + `serde_json` + `dirs`（原子写入 JSON UI 状态）

---

## 项目架构与目录结构

```text
shunt/
├── crates/
│   ├── shunt-core/                   # 纯 Rust 核心引擎（零 UI 框架依赖）
│   │   ├── src/
│   │   │   ├── git/                  # 14 个核心模块（状态/暂存/Diff/图谱/分支/远端/冲突/监听等）
│   │   │   ├── commands/             # 无框架异步命令封装层（tokio::task::spawn_blocking）
│   │   │   └── lib.rs                # 公共导出入口
│   │   └── tests/                    # 核心引擎集成与对抗边界测试（47 项 + 10 项单测）
│   └── shunt-gpui/                   # 原生 GPUI 桌面应用（bin: shunt）
│       ├── assets/                   # 嵌入式品牌图标与 Windows 资源（icon.ico / icon.png / favicon-32.png / shunt.rc）
│       ├── build.rs                  # Windows 平台内嵌 `.exe` 图标与版本元数据脚本
│       ├── src/
│       │   ├── app.rs                # 三栏可拖拽主工作台、全局快捷键与通知消费
│       │   ├── main.rs               # 启动入口、字体探测与窗口配置
│       │   ├── state.rs              # 全局状态机（6 个竞态防护序号 + 350ms 监听防抖）
│       │   ├── theme.rs              # Dark Modern / Light 双主题语义色板与字体配置
│       │   ├── persistence.rs        # 10 个 UI 持久化键（原子读写与区间 clamp）
│       │   ├── icons.rs              # AllAssets + 品牌图标资源源与语义图标映射
│       │   ├── utils/                # 纯 Rust 算法（file_tree / inline_diff / syntax_highlight）
│       │   ├── components/           # 全局错误横幅（ErrorAlert）等公共组件
│       │   └── views/                # 12 个业务视图（欢迎页/顶栏/状态栏/侧栏/提交箱/状态树/Diff/冲突/图谱）
│       └── GPUI_API_NOTES.md         # GPUI 0.3 & gpui-component 1.0 API 实测速查
├── tests/                            # 独立端到端生命周期测试套件（shunt-e2e-tests）
├── Cargo.toml                        # 纯 Rust Workspace 配置
├── Cargo.lock                        # 唯一根级锁文件
├── GPUI_MIGRATION_SPEC.md            # 视觉令牌、交互与架构规格书
└── .github/workflows/ci.yml          # 纯 Rust CI 工作流
```

---

## 核心功能特性

- **多仓库工作台**：欢迎页支持打开本地仓库、递归扫描工作区目录（最多 3 层）、手动输入路径与最近历史管理；顶栏支持快速搜索切换多仓库。
- **双主题与中文字体**：完整复刻 `Dark Modern` 与 `Light` 双主题语义配色，启动时安全探测 Windows 已安装中文字体与等宽字体。
- **三栏可拖拽布局**：侧栏、源代码管理区、提交图谱详情均支持拖拽调整与尺寸持久化；支持窗口聚焦 1500ms 节流静默刷新与仓库变更 350ms 防抖监听。
- **侧边栏全 CRUD**：本地/远程分支（目录前缀树折叠、新建/切换/重命名/合并、未合并二段式 `-D` 强制删除确认）、标签（轻量/附注、创建/删除）、储藏（保存/应用/弹出/丢弃/查看变更文件）。
- **暂存与原子提交**：合并冲突/暂存/更改三分组，Compact Folders 文件树/列表切换，单文件/目录/分组/Hunk 级 Stage/Unstage/Discard，支持 Amend、自定义作者身份与一键提交并推送。
- **专业 Diff 与冲突解决**：Unified 行内与 Split 并排视图，语法着色 + 词级行内差异 + 页内搜索高亮三层融合，忽略空白、自动换行、大文件虚拟列表与截断加载；内置四路冲突解决面板（Merged/Ours/Theirs/Base）。
- **矢量提交图谱**：`uniform_list` 定高虚拟列表与三次贝塞尔矢量车道绘制，分支/远端过滤、300ms 防抖关键词搜索、无限分页、提交详情与多父提交切换、完整提交右键菜单（Detach Checkout / Create Branch / Create Tag / Cherry-pick / Revert / Reset Soft|Mixed|Hard）。

---

## 全局快捷键

| 快捷键 | 作用 | 输入框聚焦时 |
| --- | --- | --- |
| `Ctrl+B` | 折叠 / 展开左侧侧边栏 | 自动规避 |
| `Ctrl+1` | 切换到「更改」视图 | 自动规避 |
| `Ctrl+2` | 切换到「提交图谱」视图 | 自动规避 |
| `F5` / `Ctrl+Shift+R` | 刷新仓库状态与提交历史 | 始终生效 |
| `Ctrl+F`（Diff 视图内） | 打开页内搜索条 | 在 Diff 内响应 |
| `Ctrl+Enter`（提交框内） | 提交当前暂存改动 | 在提交框内响应 |

---

## 构建、运行与测试

### 环境要求

- Rust 工具链（`stable`，本项目基于 `rustc 1.100.0` / Windows 验证）
- 系统已安装 Git

### 常用命令

```bash
# 类型检查桌面端
cargo check -p shunt-gpui

# Debug 构建并启动
cargo build -p shunt-gpui
cargo run -p shunt-gpui

# Release 构建（Windows 自动隐藏控制台窗口并嵌入应用图标）
cargo build -p shunt-gpui --release

# 运行全部工作区测试（shunt-core 57 + shunt-e2e-tests 18 + shunt-gpui 29 = 104 项）
cargo test --workspace
```

---

## 测试套件说明

- `cargo test -p shunt-core`：核心引擎单元测试（10）+ 对抗边界/提交/Diff/图谱/Phase2/仓库/暂存/状态集成测试（47），共 **57 项**。
- `cargo test -p shunt-e2e-tests`：生命周期 E2E（1）+ Tier1 功能测试（11）+ Tier2 边界测试（6），共 **18 项**。
- `cargo test -p shunt-gpui`：主题/持久化/文件树/行内 Diff/语法高亮/分支树与冲突解析/图谱布局单元测试，共 **29 项**。
