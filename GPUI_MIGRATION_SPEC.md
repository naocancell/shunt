# My Git 前端 → GPUI 1:1 迁移规格书

> 本文档基于现有 React + TypeScript + Tailwind + Tauri 前端源码及 `src-tauri/src/commands/*` 后端命令层逐行只读梳理生成，作为多个 GPUI UI worker 并行开发的**唯一真源（Single Source of Truth）**。文中所有颜色值、像素尺寸、交互文案、校验规则、算法阈值及后端命令参数均直接摘自当前源码，未作主观删改。

---

## 目录

1. [双主题与视觉令牌](#1-双主题与视觉令牌)
2. [全局布局与持久化状态](#2-全局布局与持久化状态)
3. [模块级 1:1 功能与交互契约](#3-模块级-11-功能与交互契约)
   - [3.1 WelcomeView（空态引导页）](#31-welcomeview空态引导页)
   - [3.2 Header（44px 顶部工作台导航栏）](#32-header44px-顶部工作台导航栏)
   - [3.3 Sidebar（左侧分支/标签/储藏树）](#33-sidebar左侧分支标签储藏树)
   - [3.4 StatusPanel（工作区变动面板）](#34-statuspanel工作区变动面板)
   - [3.5 CommitBox（顶部紧凑提交区）](#35-commitbox顶部紧凑提交区)
   - [3.6 DiffViewer & SplitDiffView（差异对比工作台）](#36-diffviewer--splitdiffview差异对比工作台)
   - [3.7 ConflictResolverPanel（内嵌三方合并冲突解决面板）](#37-conflictresolverpanel内嵌三方合并冲突解决面板)
   - [3.8 CommitGraph & GraphCanvas & CommitDetailPanel](#38-commitgraph--graphcanvas--commitdetailpanel)
   - [3.9 Common 公共组件](#39-common-公共组件)
4. [全局快捷键表](#4-全局快捷键表)
5. [纯前端工具算法规格（Rust 翻译蓝本）](#5-纯前端工具算法规格rust-翻译蓝本)
   - [5.1 fileTree.ts（文件树与 Compact Folders 引擎）](#51-filetreets文件树与-compact-folders-引擎)
   - [5.2 inlineDiff.ts（词级行内差异与并排对齐构造器）](#52-inlinediffts词级行内差异与并排对齐构造器)
   - [5.3 syntaxHighlight.ts（轻量词法着色与三层区间融合器）](#53-syntaxhighlightts轻量词法着色与三层区间融合器)
6. [核心状态机、异步联动与后端调用清单](#6-核心状态机异步联动与后端调用清单)
   - [6.1 竞态防护序号](#61-竞态防护序号)
   - [6.2 操作 → 状态刷新矩阵](#62-操作--状态刷新矩阵)
   - [6.3 文件监听与窗口聚焦防抖规则](#63-文件监听与窗口聚焦防抖规则)
   - [6.4 错误码与规范化规则](#64-错误码与规范化规则)
   - [6.5 完整后端命令与 UI 动作映射表](#65-完整后端命令与-ui-动作映射表)
7. [GPUI 迁移差异与并查清单](#7-gpui-迁移差异与并查清单)

---

## 1. 双主题与视觉令牌

> 默认主题为 **`dark`（VS Code Dark Modern）**；`localStorage['my-git:theme'] === 'light'` 时切换为 `light`。

### 1.1 核心语义色板

来源：`src/index.css`（`:root` 为 Light，`.dark` 为 Dark Modern）与 `tailwind.config.js`。

| 令牌名 | Light (`:root`) | Dark Modern (`.dark`) | 用途 |
|---|---|---|---|
| `bg` (`--git-bg`) | `#FFFFFF` (`rgb(255, 255, 255)`) | `#181818` (`rgb(24, 24, 24)`) | 主编辑/Diff/图谱画布 |
| `panel` (`--git-panel`) | `#F6F8FA` (`rgb(246, 248, 250)`) | `#1F1F1F` (`rgb(31, 31, 31)`) | 侧边栏/顶栏/底栏 |
| `overlay` (`--git-overlay`) | `#FFFFFF` (`rgb(255, 255, 255)`) | `#252526` (`rgb(37, 37, 38)`) | 浮层/右键菜单/弹窗/搜索栏 |
| `elevated` (`--git-elevated`) | `#F0F3F6` (`rgb(240, 243, 246)`) | `#2B2B2D` (`rgb(43, 43, 45)`) | 次级卡片/计数徽标/禁用按钮 |
| `border` (`--git-border`) | `#D0D7DE` (`rgb(208, 215, 222)`) | `#2E2E30` (`rgb(46, 46, 48)`) | 主分割线（1px） |
| `border-muted` (`--git-border-muted`) | `#E5E9EE` (`rgb(229, 233, 238)`) | `#252528` (`rgb(37, 37, 40)`) | 弱分割线/行线/树缩进导引线 |
| `hover` (`--git-hover`) | `#EAEEF2` (`rgb(234, 238, 242)`) | `#2A2D2E` (`rgb(42, 45, 46)`) | 列表悬浮态 |
| `active` (`--git-active`) | `#DCE3EB` (`rgb(220, 227, 235)`) | `#37373D` (`rgb(55, 55, 61)`) | 激活段式按钮/按下态 |
| `text` (`--git-text`) | `#1F2328` (`rgb(31, 35, 40)`) | `#E2E6EB` (`rgb(226, 230, 235)`) | 主文本 |
| `muted` (`--git-muted`) | `#59636E` (`rgb(89, 99, 110)`) | `#9BA1AA` (`rgb(155, 161, 170)`) | 次级辅助文本 |
| `faint` (`--git-faint`) | `#8A949E` (`rgb(138, 148, 158)`) | `#686E78` (`rgb(104, 110, 120)`) | 弱提示/行号/导引线 |
| `accent` (`--git-accent`) | `#0969DA` (`rgb(9, 105, 218)`) | `#4DAAFC` (`rgb(77, 170, 252)`) | 强调高亮文字/图标 |
| `accent-em` (`--git-accent-em`) | `#0078D4` (`rgb(0, 120, 212)`) | `#0078D4` (`rgb(0, 120, 212)`) | 主强调蓝（聚焦框/菜单选中/按钮） |
| `select` (`--git-select`) | `rgba(0, 120, 212, 0.12)` | `rgba(0, 120, 212, 0.20)` | 列表项选中底色 |
| `select-hover` (`--git-select-hover`) | `rgba(0, 120, 212, 0.18)` | `rgba(0, 120, 212, 0.28)` | 选中态悬浮底色 |
| `primary` (`--git-primary`) | `#1A7F37` (`rgb(26, 127, 55)`) | `#238636` (`rgb(35, 134, 54)`) | 主提交按钮绿 |
| `primary-hover` (`--git-primary-hover`) | `#166C2E` (`rgb(22, 108, 46)`) | `#2EA043` (`rgb(46, 160, 67)`) | 主提交按钮悬浮 |
| `primary-active` (`--git-primary-active`) | `#135E28` (`rgb(19, 94, 40)`) | `#2C974B` (`rgb(44, 151, 75)`) | 主提交按钮按下 |
| `added` (`--git-added`) | `#1A7F37` (`rgb(26, 127, 55)`) | `#73C991` (`rgb(115, 201, 145)`) | 新增/已暂存/未跟踪 |
| `added-bg` (`--git-added-bg`) | `rgba(46, 160, 67, 0.12)` | `rgba(46, 160, 67, 0.14)` | 新增行底色 |
| `added-bg-em` (`--git-added-bg-em`) | `rgba(46, 160, 67, 0.24)` | `rgba(46, 160, 67, 0.28)` | 新增行悬浮/强调底色 |
| `deleted` (`--git-deleted`) | `#CF222E` (`rgb(207, 34, 46)`) | `#F14C4C` (`rgb(241, 76, 76)`) | 删除/危险操作/错误 |
| `deleted-bg` (`--git-deleted-bg`) | `rgba(207, 34, 46, 0.10)` | `rgba(241, 76, 76, 0.14)` | 删除行/错误条底色 |
| `deleted-bg-em` (`--git-deleted-bg-em`) | `rgba(207, 34, 46, 0.20)` | `rgba(241, 76, 76, 0.28)` | 删除行悬浮/强调底色 |
| `modified` (`--git-modified`) | `#9A6700` (`rgb(154, 103, 0)`) | `#E2C08D` (`rgb(226, 192, 141)`) | 修改/警告/标签/未提交虚拟行 |
| `modified-bg` (`--git-modified-bg`) | `rgba(154, 103, 0, 0.12)` | `rgba(226, 192, 141, 0.15)` | 修改/警告/Tag 徽章底色 |
| `renamed` (`--git-renamed`) | `#8250DF` (`rgb(130, 80, 223)`) | `#B180D7` (`rgb(177, 128, 215)`) | 重命名/复制/远端分支/合并标签 |
| `renamed-bg` (`--git-renamed-bg`) | `rgba(130, 80, 223, 0.12)` | `rgba(177, 128, 215, 0.16)` | 远端分支徽章/重命名底色 |
| `conflict` (`--git-conflict`) | `#D1242F` (`rgb(209, 36, 47)`) | `#F46060` (`rgb(244, 96, 96)`) | 合并冲突文字/图标/边框 |
| `conflict-bg` (`--git-conflict-bg`) | `rgba(209, 36, 47, 0.14)` | `rgba(244, 96, 96, 0.18)` | 合并冲突分组/横幅底色 |
| `canvas-bg` (`--git-canvas-bg`) | `#FFFFFF` | `#181818` | 图谱节点隔离描边背景 |
| `lane-0` (`--git-lane-0`) | `#0969DA` | `#4DAAFC` | 图谱第 0 车道（主干蓝） |
| `lane-1` (`--git-lane-1`) | `#1A7F37` | `#73C991` | 图谱第 1 车道（绿） |
| `lane-2` (`--git-lane-2`) | `#BF8700` | `#E2C08D` | 图谱第 2 车道（琥珀） |
| `lane-3` (`--git-lane-3`) | `#BF3989` | `#F778BA` | 图谱第 3 车道（粉） |
| `lane-4` (`--git-lane-4`) | `#8250DF` | `#B180D7` | 图谱第 4 车道（紫） |
| `lane-5` (`--git-lane-5`) | `#BC4C00` | `#F0883E` | 图谱第 5 车道（橙） |
| `lane-6` (`--git-lane-6`) | `#0E8A8A` | `#39C5CF` | 图谱第 6 车道（青） |
| `lane-7` (`--git-lane-7`) | `#CF222E` | `#F14C4C` | 图谱第 7 车道（红） |
| `scrollbar-thumb` | `rgba(100, 112, 125, 0.35)` | `rgba(121, 121, 121, 0.38)` | 滚动条滑块默认态 |
| `scrollbar-thumb-hover` | `rgba(100, 112, 125, 0.55)` | `rgba(145, 145, 145, 0.58)` | 滚动条滑块悬浮态 |

其他全局视觉常量：
- 文本选区底色（`::selection`）：`rgba(0, 120, 212, 0.35)`
- 键盘焦点框（`:focus-visible`）：`1.5px solid #0078D4`，内缩偏移 `-1px`
- 模态遮罩层：`rgba(0, 0, 0, 0.55)` + 轻微背景模糊 `2px`
- Diff 行内词级变更底色：
  - 删除词段：Light `deleted @ 30%`，Dark `deleted @ 35%`，圆角 `2px`
  - 新增词段：Light `added @ 30%`，Dark `added @ 35%`，圆角 `2px`
- Diff 搜索命中底色：
  - 当前聚焦命中（`isActiveMatch`）：背景 `#FBBF24`（amber-400，Light 为 `90%`），文字 `#020617`（slate-950），圆角 `2px`，1px 描边 `#F59E0B`（80%）；**覆盖语法着色**
  - 普通命中：Light `rgba(252, 211, 77, 0.45)`（amber-300/45），Dark `rgba(251, 191, 36, 0.30)`（amber-400/30），圆角 `2px`
- Split 空侧占位斜纹背景：`repeating-linear-gradient(-45deg, transparent 0..5px, rgb(border / 0.22) 5..6px)` + 底色 `panel @ 45%`
- 语法高亮颜色（`SYNTAX_TOKEN_CLASSES`）：

| Token 类型 | Light（Tailwind 参考值） | Dark Modern | 额外样式 |
|---|---|---|---|
| `plain` | 继承 `text` | 继承 `text` | — |
| `comment` | `rgba(4, 120, 87, 0.8)` (`emerald-700/80`) | `#6A9955` | 斜体 italic |
| `string` | `#B45309` (`amber-700`) | `#CE9178` | — |
| `keyword` | `#7E22CE` (`purple-700`) | `#C586C0` | — |
| `number` | `#0F766E` (`teal-700`) | `#B5CEA8` | — |
| `type` | `#0E7490` (`cyan-700`) | `#4EC9B0` | — |
| `property` | `#0369A1` (`sky-700`) | `#9CDCFE` | — |
| `punctuation` | `muted` | `muted` | — |

- 提交详情作者首字母头像 6 色色板（`hash = (hash * 31 + charCode) >>> 0`，对 6 取模）：
  - 0: sky（底 `rgba(14,165,233,0.20)`，字 `#38BDF8`，边 `rgba(14,165,233,0.30)`）
  - 1: emerald（底 `rgba(16,185,129,0.20)`，字 `#34D399`，边 `rgba(16,185,129,0.30)`）
  - 2: amber（底 `rgba(245,158,11,0.20)`，字 `#FBBF24`，边 `rgba(245,158,11,0.30)`）
  - 3: violet（底 `rgba(139,92,246,0.20)`，字 `#A78BFA`，边 `rgba(139,92,246,0.30)`）
  - 4: rose（底 `rgba(244,63,94,0.20)`，字 `#FB7185`，边 `rgba(244,63,94,0.30)`）
  - 5: cyan（底 `rgba(6,182,212,0.20)`，字 `#22D3EE`，边 `rgba(6,182,212,0.30)`）
- 文件树扩展名图标颜色：
  - `ts`/`tsx`: `#38BDF8`（sky-400）
  - `js`/`jsx`/`mjs`/`cjs`: `#FBBF24`（amber-400）
  - `rs`: `#FB923C`（orange-400）
  - `json`/`lock`: `#FACC15`（yellow-400）
  - `css`/`scss`/`less`: `#818CF8`（indigo-400）
  - `html`/`svg`: `#FB7185`（rose-400）
  - `md`/`txt`/`patch`: `muted`
  - `toml`/`yaml`/`yml`/`env`: `muted`
  - `png`/`jpg`/`jpeg`/`gif`/`webp`/`ico`: `#34D399`（emerald-400）
  - 其他：`faint`

### 1.2 字体、字号、行高、圆角、间距与滚动条

- **Sans 字体栈**：`-apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans SC", "Microsoft YaHei", Helvetica, Arial, sans-serif`（Windows GPUI 建议主字体 `"Segoe UI"` / `"Microsoft YaHei"` / `"Noto Sans SC"`）。
- **Mono 字体栈**：`"JetBrains Mono", "Cascadia Code", ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, "Liberation Mono", monospace`。
- **全局字号与行高**：正文 `13px`，行高 `1.5`（`19.5px`），字距 `0.005em`。
- **各区域字号规范**：
  - 弹窗标题 / Welcome 主标题：`14px`（Modal） / `20px`（Welcome `h1`）
  - 正文/输入框/文件树行/按钮：`13px`
  - Diff 代码正文：`12.5px`（行高固定 `22px`）
  - CommitGraph 提交行：`12.5px`（行高固定 `30px`）
  - 次级按钮/下拉项/搜索框/Sidebar 行：`12px`
  - 状态栏/分组标题/Badges/行号/时间：`11px`（分组标题大写 + `tracking-wider`）
  - 极小角标（ahead/behind、HEAD 标签、BIN、提交者绝对时间）：`10px` ~ `10.5px`
- **圆角规范**：
  - 徽标/药丸标签：`9999px`（计数圆球）或 `4px`（Ref 药丸、菜单项、段式切换内部激活块）
  - 行内差异/搜索高亮：`2px`
  - 按钮/输入框/小卡片：`6px`（`rounded-md`） / `4px`（`rounded`）
  - 弹窗/下拉浮层/Welcome 入口卡片：`8px`（`rounded-lg`）
  - 品牌图标容器：`12px`（`rounded-xl`）
- **滚动条规范**：宽/高 `9px`，透明轨道，滑块圆角 `5px`，四周保留 `2px` 透明边距（实际可见厚度 `5px`）。
- **常用间距与行高**：
  - Header 高度：`44px`（`h-11`）
  - StatusBar 高度：`24px`（`h-6`）
  - CommitGraph 工具栏：`40px`（`h-10`），表头：`24px`（`h-6`），每行：`30px`，底部加载状态条：`34px`
  - CommitDetailPanel 变更文件工具栏：`32px`（`h-8`）
  - StatusPanel 分组头：`26px`，文件树/目录行：`26px`
  - Sidebar 分支/标签行：`26px`
  - Diff 行高：`22px`（非换行定高 `22px`；自动换行 `min-height: 22px`）
  - 轻量动画：抽屉滑入 `translateX(18px) → 0, opacity 0 → 1` `140ms ease-out`；菜单/弹窗弹出 `scale(0.97) → 1, opacity 0 → 1` `100ms ease-out`。

---

## 2. 全局布局与持久化状态

### 2.1 窗口与三栏工作台骨架

原 `src-tauri/tauri.conf.json` 定义窗口：标题 `"my-git"`，默认 `1280×800`，最小 `960×640`。（注：GPUI 新工程骨架如设为 `900×600` 也可兼容，推荐对齐 `960×640` 以确保 `Sidebar(200) + SCM(260) + Diff(360)` 最小宽度总和无挤压。）

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ Header (44px, bg: panel, border-b: border)                              │
├─────────────────────────────────────────────────────────────────────────┤
│ ErrorAlert (条件渲染，仅 error != null 时出现，bg: deleted-bg)           │
├─────────────────┬───────────────────────────────────────────────────────┤
│                 │ activeView == 'changes':                              │
│ Sidebar         │ ┌──────────────────┬────────────────────────────────┐ │
│ (default 252px  │ │ CommitBox (top,  │ DiffViewer                     │ │
│  min 200px      │ │ auto height)     │ (workspace 模式; 或 Conflict   │ │
│  max 380px      │ ├──────────────────┤  ResolverPanel)                │ │
│  可折叠)         │ │ StatusPanel      │                                │ │
│                 │ │ (flex-1 滚动)    │                                │ │
│                 │ └──────────────────┴────────────────────────────────┘ │
│                 │ activeView == 'history':                              │
│                 │ ┌───────────────────────────────────────────────────┐ │
│                 │ │ CommitGraph Toolbar (40px)                        │ │
│                 │ ├───────────────────────────────────────────────────┤ │
│                 │ │ Graph Header (24px) + Canvas + 虚拟列表 (56%)      │ │
│                 │ ├───────────────────────────────────────────────────┤ │
│                 │ │ CommitDetailPanel (44%, 可折叠)                    │ │
│                 │ │ ┌──────────────┬────────────────────────────────┐ │ │
│                 │ │ │ Meta+FileTree│ DiffViewer (history 模式)      │ │ │
│                 │ │ └──────────────┴────────────────────────────────┘ │ │
│                 │ └───────────────────────────────────────────────────┘ │
├─────────────────┴───────────────────────────────────────────────────────┤
│ StatusBar (24px, bg: panel, border-t: border)                           │
└─────────────────────────────────────────────────────────────────────────┘
```

- 当 `showWelcome = !repoPath || (!repoInfo && !loading)` 为真时，主工作区整块替换为 `WelcomeView`（Header、ErrorAlert、StatusBar 依然常驻显示）。
- **分栏参数汇总**（均由 `ResizableSplit` 实现，1px 分割线 + 7px 隐形热区 + 双击恢复默认）：

| 分割器 ID / `storageKey` | 方向 | 固定侧 (`primary`) | 默认尺寸 | 最小 | 最大 | 对向最小 | 可折叠 |
|---|---|---|---|---|---|---|---|
| `mygit-split-sidebar` | horizontal | `first`（Sidebar） | `252px` | `200px` | `380px` | `480px` | 是（`sidebarCollapsed`） |
| `mygit-split-scm` | horizontal | `first`（CommitBox+StatusPanel） | `340px` | `260px` | `500px` | `360px` | 否 |
| `mygit-split-graph-detail` | vertical | `second`（CommitDetailPanel） | `clamp(220, 520, round(max(480, vh-108)*0.44))` | `180px` | `640px` | `150px` | 是（`!showDetailPanel`） |
| `mygit-split-commit-detail` | horizontal | `first`（Meta+FileTree） | `340px` | `250px` | `560px` | `280px` | 否 |

> 注：Changes 面板左侧的 `CommitBox` 与 `StatusPanel` **不是**可拖拽垂直分栏，而是 `flex-col`：`CommitBox` 固定在顶部、高度随 `textarea` 自适应（60px~156px），`StatusPanel` 为 `flex-1 min-h-0` 占据剩余空间。

### 2.2 StatusBar（24px 底部状态栏）组成

背景 `panel`，顶部 `1px border`，水平内边距 `12px`，字号 `11px`，文字 `muted`。

- **左侧组**（`gap: 12px`）：
  1. 运行环境与监听状态圆点（`6×6px` 圆形）：
     - `syncLoading || loading`：`modified` 色 + 呼吸脉冲动画
     - 桌面端（原生监听生效）：`added` 色 + Radio 图标 + 文案 **`实时监听`**
     - 预览模式：`accent` 色 + 文案 `浏览器预览`
  2. 当前分支按钮（仅 `repoInfo` 存在）：GitBranch 图标（`accent`）+ `is_detached ? "HEAD (游离)" : (currentBranch || "HEAD")`（最大宽 180px 截断）+ 可选 `↑{ahead}` / `↓{behind}`（`10px faint`）；点击切换至 `history` 视图。
  3. HEAD 短 SHA 复制按钮（仅 `repoInfo.head_commit_sha` 存在）：等宽 `HEAD {sha[..7]}`，点击复制完整 SHA、显示 Check 图标（`added`）1500ms 并触发 info notice `已复制 HEAD SHA：{sha[..7]}`。
  4. 仓库中间态徽章（仅 `repoInfo.repo_state != 'CLEAN'`）：`conflict-bg` 底、`conflict` 粗体等宽显示枚举原文（`MERGE` / `REBASE` / `CHERRY_PICK` / `REVERT`）。
- **右侧组**（`gap: 12px`）：
  1. 冲突与变动计数按钮（仅 `repoInfo` 存在，点击切换至 `changes` 视图）：
     - 若 `status.has_conflicts`：AlertTriangle 图标 + `{conflictCount} 冲突`（`conflict` 粗体）
     - `{totalChanges} 变动`（`conflictCount` 与 `nonConflictUnstaged` 按 path 去重计算，避免重复计数）
  2. 快捷键提示（中等及以上宽度显示）：`Ctrl+B 侧栏 · Ctrl+1/2 视图`（`faint`）
  3. 编码标识：`UTF-8`（等宽）
  4. 版本标识：`my-git v0.1.0`（`faint` 等宽）

### 2.3 持久化键与默认值（localStorage）

| Key | 类型 / 格式 | 默认值 | 读取校验规则 / 上限 |
|---|---|---|---|
| `my-git:repositories` | JSON `RepositoryInfo[]` | `[]` | 非数组回退 `[]`；最多保留前 `100` 条（最近打开置顶去重） |
| `my-git:workspace-root` | string \| null | `null` | `scanWorkspace` 成功时写入 |
| `my-git:theme` | `'dark' \| 'light'` | `'dark'` | 仅严格等于 `'light'` 时取 `'light'`，其余一律 `'dark'` |
| `my-git:file-view-mode` | `'tree' \| 'list'` | `'tree'` | 仅严格等于 `'list'` 时取 `'list'`，其余 `'tree'` |
| `my-git:diff-view-mode` | `'unified' \| 'split'` | `'unified'` | 仅严格等于 `'split'` 时取 `'split'`，其余 `'unified'` |
| `my-git:sidebar-collapsed` | `'true' \| 'false'` | `false` | 严格等于 `'true'` 为 `true` |
| `mygit-split-sidebar` | 数字字符串（px） | `252` | clamp `[200, 380]` 取整 |
| `mygit-split-scm` | 数字字符串（px） | `340` | clamp `[260, 500]` 取整 |
| `mygit-split-graph-detail` | 数字字符串（px） | 动态约 44% | clamp `[180, 640]` 取整 |
| `mygit-split-commit-detail` | 数字字符串（px） | `340` | clamp `[250, 560]` 取整 |

> **未持久化**的运行时 UI 状态（每次启动重置为默认）：`activeView='changes'`、`diffIgnoreWhitespace=false`、`diffWordWrap=false`、`graphBranchFilter=null`、`graphSearchQuery=''`、`graphIncludeRemotes=true`、各折叠组默认全部展开、文件树默认全部展开。
> **GPUI 迁移建议**：使用单一 JSON 配置文件（如 `dirs::config_dir()/my-git/ui_state.json`）承载以上全部 10 个键，写入采用原子替换（写临时文件后 rename）。

---

## 3. 模块级 1:1 功能与交互契约

### 3.1 WelcomeView（空态引导页）

源码：`src/components/Welcome/WelcomeView.tsx`

- **触发时机**：`!repoPath || (!repoInfo && !loading)`。
- **启动自动行为**：首次挂载时若 `repositories[0].path` 存在，自动调用 `openRepo(repositories[0].path)`；桌面端无历史则停留在 `WelcomeView`（预览模式自动打开演示仓库）。
- **页面组成**（居中 `max-w-3xl`，垂直间距 `32px`，纵向可滚动）：
  1. **品牌区**：`48×48px` 圆角图标容器（`favicon-32.png`）、标题 `欢迎使用 my-git`、副标题描述。
  2. **三大入口卡片**（3 列网格，窄屏 1 列，gap `12px`）：
     - `打开本地仓库`：调用系统目录选择对话框（标题 `选择 Git 仓库文件夹`）→ `openRepo(dir)`；`loading` 时禁用。
     - `扫描工作区文件夹`（扫描中显示 `正在扫描工作区…`）：调用目录选择（标题 `选择工作区根目录（扫描其下所有 Git 仓库）`）→ `scanWorkspace(dir, 3)`；`scanning` 时禁用；若当前未打开仓库且扫描结果非空，自动打开第一条。
     - `打开内置演示仓库`：GPUI 桌面端可选保留或隐藏（原为浏览器 Mock 入口，调用 `openRepo('demo://my-git')`）。
  3. **手动输入路径直达栏**：单行等宽输入框（占位符 `或直接输入/粘贴本地 Git 仓库路径（如 D:/Projects/my-app），回车立即打开…`）+ `打开路径` 按钮（`accent-em` 底白字；`loading || !manualPath.trim()` 禁用）；提交后清空输入并调用 `openRepo(trimmed)`。
  4. **最近打开仓库列表**（仅 `repositories.length > 0` 显示，最多展示前 `8` 条，2 列网格）：
     - 标题 `最近打开 ({repositories.length})`；若 `workspaceRoot` 非空，右侧显示 `重新扫描工作区` 按钮（`scanning` 时图标旋转并禁用，调用 `scanWorkspace(workspaceRoot, 3)`）。
     - 每张卡片展示仓库名、当前分支药丸（如有）、完整路径（单行截断，tooltip 完整路径）；点击整卡调用 `openRepo(repo.path)`。
     - 卡片悬浮时右侧显示 `×` 移除按钮（tooltip `从历史列表移除`），阻止冒泡并调用 `removeRepository(repo.path)`（**不删除磁盘文件**；若移除的是当前仓库且列表剩余项 > 0，自动切换至新列表第 0 项；若清空则停止监听并清空全部仓库状态回到 WelcomeView）。
  5. **底部快捷键微提示**：`Ctrl+B 折叠侧边栏`、`Ctrl+1 / 2 切换源代码管理 / 图谱`、`F5 刷新状态`。

### 3.2 Header（44px 顶部工作台导航栏）

源码：`src/components/Header/Header.tsx`

- **高度**：固定 `44px`，背景 `panel`，底部 `1px border`，三段 Flex（左 `flex-1` / 中 `shrink-0` / 右 `flex-1 justify-end`）。
- **左侧区**：
  1. 品牌图标（`24×24px`）+ `my-git` 文字（窄屏隐藏）+ 16px 竖分割线。
  2. **多仓库快速切换下拉器**（按钮高度 `28px`，最大宽 `220px`，显示当前 `repoInfo.name` 或 `选择仓库…`，箭头随展开旋转 180°）：
     - 打开时自动聚焦搜索框（延迟 30ms），支持外部点击与 `Esc` 关闭（同时收起手动输入条）。
     - 下拉浮层宽 `320px`（`overlay` 底、`border` 边、圆角 `8px`）：
       - 顶部搜索框：`搜索已打开仓库…`（按 `name` 或 `path` 大小写不敏感匹配）+ 清空 `×` 按钮。
       - 仓库列表（最大高 `240px` 滚动）：当前激活项 `select` 底色并左侧打勾（`accent`）；显示名 + 分支小标签 + 路径；悬浮右侧显示移除 `×` 按钮（`从列表移除（不删除磁盘文件）`）。无历史时显示 `暂无历史仓库，可从下方打开或扫描`，无搜索结果时显示 `未找到匹配的仓库`。
       - 可折叠手动输入条（点击 `手动输入路径` 展开）：输入框 `粘贴本地仓库绝对路径，回车打开…` + `打开` 按钮。
       - 底部动作区：`打开本地仓库`、`扫描工作区`（扫描中显示 `扫描中…`）、`手动输入路径`；（非桌面宿主额外显示 `打开演示仓库`）。
  3. **当前分支状态药丸**（仅 `repoInfo` 存在，高 `28px`，最大宽 `230px`）：
     - 游离态：`modified-bg` 底、`modified` 边框/文字，显示 `HEAD @ {sha[..7] || 'detached'}`。
     - 正常态：`bg` 底、`border` 边框、`text` 文字，显示 `currentBranch || 'HEAD'`。
     - 若 `ahead > 0 || behind > 0`：左侧 1px 分隔线后显示 `↑{ahead}`（`added`）和/或 `↓{behind}`（`modified`）。
  4. **仓库中间态警示徽章**（仅 `repo_state != 'CLEAN'`）：`conflict-bg` 底、`conflict` 边/字，图标 AlertTriangle + 映射文案：
     - `MERGE` → `合并中`
     - `REBASE` → `变基中`
     - `CHERRY_PICK` → `遴选中`
     - `REVERT` → `回滚中`
- **中部区**：
  1. **侧边栏折叠开关**（仅 `repoInfo` 存在，`28×28px`）：展开态高亮 `select` 底/`accent` 图标（PanelLeftClose），折叠态 `bg` 底/`muted` 图标（PanelLeftOpen）；tooltip `展开/折叠侧边栏 (Ctrl+B)`。
  2. **视图段式切换器**（`bg` 底、`border` 边、内边距 `2px`）：
     - `源代码管理`（`changes`，`Ctrl+1`）：附加计数药丸——有冲突时显示 `!{conflictCount || totalChanges}`（`conflict` 底白字）；无冲突且 `totalChanges > 0` 时显示 `{totalChanges}`（激活时 `accent-em` 底白字，未激活时 `hover` 底 `muted` 字）。
     - `提交图谱`（`history`，`Ctrl+2`）。
- **右侧区**（`busy = loading || syncLoading`）：
  1. **同步操作组**（仅 `repoInfo` 存在，全部在 `busy` 时禁用）：
     - `抓取`（`fetchRepo()`）：`syncAction == 'fetch'` 时显示旋转 Loader2（`accent`），否则 CloudDownload；窄屏隐藏文字。
     - `拉取`（`pullRepo()`）：`behind > 0` 时高亮为 `modified-bg` 底 + `modified` 边/字并在右侧显示 `↓{behind}`；`syncAction == 'pull'` 时旋转 Loader2。
     - `推送`（`pushRepo()`）：`ahead > 0` 时高亮为 `accent-em/15` 底 + `accent-em/45` 边 + `accent` 字并在右侧显示 `↑{ahead}`；`syncAction == 'push'` 时旋转 Loader2。
  2. 16px 竖分割线。
  3. **刷新按钮**（仅 `repoInfo` 存在，`28×28px`，`busy` 时禁用）：同时触发 `refreshStatus()` 与 `loadCommits(100, 0)`；`loading` 时旋转图标。
  4. **主题切换按钮**（`28×28px`）：暗色态显示黄色 Sun（tooltip `切换为浅色主题 (Light)`），浅色态显示蓝色 Moon（tooltip `切换为暗色主题 (VS Code Dark Modern)`）。

### 3.3 Sidebar（左侧分支/标签/储藏树）

源码：`src/components/Sidebar/Sidebar.tsx`

> **与早期设想的差异说明**：现前端 **没有** 独立的「远端管理（Add/Edit/Remove Remote URL）」UI 面板，仅展示「远端分支」树并支持检出跟踪/合并/复制名称。

- **顶部统一微过滤框**：占位符 `过滤分支、标签、储藏…`，同时实时过滤四大组（分支按 `fullName`、标签按 `name`/`message`、储藏按 `message`/`branch`/`ref_name`，均大小写不敏感）；有关键字时强制展开分支子目录并显示清空 `×` 按钮。
- **四大折叠手风琴组**（默认全部展开，组间 `1px border-muted` 分隔）：

#### 组 1：本地分支（`本地分支` + 计数）
- 组头右侧 `+` 按钮：展开本组并切换**新建分支内联表单**（从当前 HEAD 创建，`startPoint = null`）：
  - 若从分支/标签右键进入，显示 `基于：{startPoint}`。
  - 输入框 `分支名（如 feature/xxx）`（`Esc` 关闭，空值禁用提交）。
  - 复选框 `创建后切换`（默认勾选 `true`）。
  - `取消` / `创建` 按钮（调用 `createBranch` 或 `createBranchAt`）。
- **分支目录树算法（`buildBranchTree`）**：
  - 按 `/` 切分构建目录树（**不**做 Compact Folders 压合，保持逐层折叠）。
  - 目录排序：自然数字序升序；分支排序：当前分支 `isCurrent` 置顶，其余自然数字序升序。
  - 根层布局：**直属分支排在文件夹之前**（符合 Fork/VS Code 习惯，如 `main` 在 `feature/` 之上）。
  - 缩进：基础 `8px`，每层步进 `12px`。
- 分支行（高 `26px`）：
  - 当前分支：`select` 底色 + 左侧 `2px accent-em` 竖条 + `8×8px` `accent` 圆点 + 粗体文字 + 右侧 `HEAD` 徽章（`accent-em/20` 底 `accent` 字）。
  - 普通分支：单击直接调用 `checkoutBranch(fullName)`；悬浮右侧显示「合并（GitMerge）」与「删除（Trash2）」快捷按钮（阻止冒泡）。
  - 上游计数：若有 `ahead > 0` 显示 `↑{ahead}`（`added-bg`），`behind > 0` 显示 `↓{behind}`（`modified-bg`）。
  - **内联重命名模式**：替换分支行内容为表单（自动聚焦，`Esc` 取消，回车/打勾提交 `renameBranch(oldName, newName)`，空值或未改动忽略）。
- **本地分支右键菜单**：
  1. `切换到此分支`（当前分支禁用）
  2. `合并到当前分支 ({currentBranch || 'HEAD'})`（当前分支禁用）
  3. `从此分支新建分支…`（打开内联表单并预填 `startPoint = fullName`）
  4. — 分割线 —
  5. `重命名分支…`（进入内联重命名）
  6. `复制分支名称`（触发 info notice）
  7. — 分割线 —
  8. `删除分支…`（危险红，当前分支禁用；打开两段式删除弹窗）
- **两段式分支安全删除弹窗（`-d` → `-D`）**：
  - 第 1 段：`标题="删除本地分支？"`，确认按钮 `确认删除`，先调 `deleteBranch(branchName, false)`。
  - 捕获异常后检测：`code === 'BRANCH_NOT_MERGED'` 或错误文本含 `not fully merged` / `未合并`：
    - 正则提取未合并提交数：`/UNMERGED_COUNT:(\d+)/i` 或 `/包含\s*(\d+)\s*个未合并/i`。
    - **清除顶部全局 `error` 横幅**，弹窗无缝升级为第 2 段：
      - 标题：`分支包含未合并提交`
      - 描述：`分支 "{branchName}" 包含 {unmergedCount} 个尚未合并到当前分支的提交！强制删除 (-D) 将丢失这些提交引用，确定继续吗？`（若未提取到数量则省略数字）
      - 警示横幅：`高危警告：强制删除未合并分支后，相关提交将变成悬空对象，仅能通过 git reflog 尝试恢复。`
      - 确认按钮：`确认强制删除 (-D)` → 调用 `deleteBranch(branchName, true)`。
- 空态：`无匹配的本地分支`。

#### 组 2：远端分支（`远端分支` + 计数）
- 同样的按 `/` 目录树（Globe 图标使用 `renamed/80` 色）。
- 单击直接调用 `checkoutBranch(fullName)`（后端自动创建/检出本地跟踪分支）；悬浮右侧显示提示文字 `检出`。
- **远端分支右键菜单**：
  1. `检出为本地跟踪分支` → `checkoutBranch(fullName)`
  2. `合并到当前分支 ({currentBranch || 'HEAD'})` → `mergeBranch(fullName)`
  3. — 分割线 —
  4. `复制远端分支名`
- 空态：`无匹配的远端分支`。

#### 组 3：标签（`标签` + 计数）
- 组头右侧 `+` 按钮：展开并切换**新建标签内联表单**（默认基于 HEAD 创建）：
  - `标签名（如 v1.0.0）`（必填，`Esc` 关闭）
  - `附注说明（留空则创建轻量标签）`（可选）
  - `取消` / `创建标签` → `createTag(name, null, msg || null)`
- 标签行（高 `26px`）：Tag 图标（附注标签 `modified` 色 + 6px `modified` 小圆点；轻量标签 `faint` 色）+ 标签名 + 右侧短 SHA（`target_sha[..7]`，悬浮时替换为 Trash2 删除按钮）。
- **标签右键菜单**：
  1. `检出标签指向的提交` → `checkoutCommit(target_sha)`
  2. `基于此标签创建分支…` → 打开新建分支表单，预填 `startPoint = target_sha` 与 `name = "release/{tag.name}"`
  3. — 分割线 —
  4. `复制标签名`
  5. `复制目标 SHA`
  6. — 分割线 —
  7. `删除标签…`（危险红；ConfirmModal：`warningBanner: null`，标题 `删除本地标签？`）
- 空态：`暂无标签`。

#### 组 4：储藏（`储藏` + 计数）
- 组头右侧 `+` 按钮：当 `totalWorktreeChanges === 0`（`staged+unstaged+untracked === 0`）时禁用；点击展开**新建储藏内联表单**：
  - `储藏说明（可选）…`
  - 复选框 `含未跟踪文件`（默认 `true`）
  - `取消` / `储藏` → `stashSave(msg || undefined, includeUntracked)`
- 储藏条目（两行紧凑卡片）：
  - 顶行：折叠箭头 + `ref_name`（如 `stash@{0}`，`elevated` 底 `accent` 字）+ `branch`（`faint`）；悬浮显示快捷按钮：`Apply`（Play）、`Pop`（Upload）、`Drop`（Trash2，弹确认框）。
  - 底行：`entry.message`（截断）+ 相对时间（`刚刚 / N 分钟前 / N 小时前 / N 天前 / zh-CN 日期`）。
  - 单击条目切换展开/收起变更文件列表；首次展开且缓存缺失时调用 `loadStashFiles(entry.index)`（加载中显示 `正在加载文件…`，为空显示 `无变更文件记录`，否则逐行显示路径及 `+add` / `-del`）。
- **储藏右键菜单**：
  1. `应用储藏 (Apply，保留条目)` → `stashApply(index)`
  2. `弹出储藏 (Pop，应用并移除)` → `stashPop(index)`
  3. `查看变更文件` / `收起变更文件`
  4. — 分割线 —
  5. `复制储藏说明`
  6. — 分割线 —
  7. `丢弃 {ref_name}…`（危险红；ConfirmModal，警示：`警告：丢弃储藏后，该条储藏中未提交的代码快照将无法直接找回。`）
- 空态：`暂无储藏记录`。

### 3.4 StatusPanel（工作区变动面板）

源码：`src/components/StatusPanel/StatusPanel.tsx` 与 `src/components/Common/FileTree.tsx`

> **分组差异说明**：现前端对齐 VS Code SCM，使用 **3 个**手风琴分组（而非 4 个）：**`合并冲突`**（仅存在冲突时置顶显示）、**`暂存的更改`**、**`更改`**（将非冲突 `unstaged` 与 `untracked` 按 `path` 去重合并展示，靠角标 `U` 与 `M`/`D` 区分）。

- **顶部 SCM 工具栏**：
  1. 实时筛选输入框：`筛选更改文件…`（大小写不敏感匹配 `path` 与 `old_path`，`Esc` 清空，有内容时显示清空 `×`）；有关键字时目录树自动全部展开，分组徽标显示 `{filtered}/{total}`。
  2. Tree / List 切换按钮（持久化到 `my-git:file-view-mode`；Tree 态高亮 `select` 底 `accent` 图标）。
  3. 全部展开按钮（`ChevronsUpDown`，非 Tree 模式或工作区干净时禁用）：同时展开 3 个手风琴与所有目录。
  4. 全部折叠按钮（`ChevronsDownUp`，非 Tree 模式或工作区干净时禁用）：折叠全部目录节点。
  5. 快捷刷新按钮（`RefreshCw`，调用 `refreshStatus()`）。
- **三组手风琴与去重规则**：
  - 唯一键（避免同一文件同时在暂存区和工作区时高亮串行）：`{bucket}:{path}`，其中 `bucket` 为 `conflict` / `staged` / `changes`。
  - `conflictItems`：先收 `status.conflicted`，再补收 `status.unstaged` 中 `status === 'CONFLICTED'` 的项（按 `path` 去重，统一标准化为 `status='CONFLICTED', is_staged=false`）。
  - `stagedItems`：`status.staged`。
  - `changesItems`：先收非冲突且不在 `conflictPaths` 中的 `status.unstaged`，再收不在 `conflictPaths` 且未重复的 `status.untracked`。
- **分组头（吸顶 `26px`）与悬浮操作**：
  1. `合并冲突`（`conflict-bg/70` 底，`conflict/30` 上下边，`conflict` 粗体徽标）：悬浮显示 `✓`（全部标记为已解决并暂存 `stageFiles(allConflictPaths)`）。
  2. `暂存的更改`（有文件时计数徽标用 `added-bg` + `added`）：悬浮显示 `-`（`unstageAll()`）。
  3. `更改`：悬浮显示 `↺`（放弃全部更改，弹 ConfirmModal；若含未跟踪文件描述中提示 `（其中包含 N 个未跟踪新文件将被从磁盘永久删除）`）与 `+`（**若存在未解决冲突，仅调用 `stageFiles(changesItems.map(p))` 防止误标冲突已解决；否则调用 `stageAll()`**）。
- **文件树/列表行（高 `26px`）**：
  - 缩进：Tree 模式目录 `paddingLeft = 8 + depth * 14`，文件 `8 + depth * 14 + 16`；List 模式文件 `12px` 并在文件名右侧显示目录路径（`11px faint mono`）；Tree 模式渲染 `1px border-muted/80` 竖导引线。
  - 目录悬浮操作：冲突组 `✓`、暂存组 `-`、更改组 `↺`（ConfirmModal）+ `+`。
  - 文件悬浮操作（位于最右状态字母徽标左侧，悬浮不引起抖动）：
    - 冲突组：`GitMerge`（打开冲突视图）+ `✓`（`stageFiles([path])`）
    - 暂存组：`-`（`unstageFiles([path])`）
    - 更改组：`↺`（ConfirmModal，对 `UNTRACKED` 提示永久删除未跟踪新文件）+ `+`（`stageFiles([path])`）
  - **状态单字母角标（右对齐固定宽 `16px`）与颜色**：
    - `ADDED` → `A`（`added`）
    - `UNTRACKED` → `U`（`added`）
    - `MODIFIED` → `M`（`modified`）
    - `DELETED` → `D`（`deleted`，**文件名加删除线 `line-through` 且 85% 不透明度**）
    - `RENAMED` → `R`（`renamed`）
    - `COPIED` → `C`（`renamed`）
    - `CONFLICTED` → `!`（`conflict` 粗体，文件名 medium）
  - 单击选中预览 Diff（冲突项同时调用 `selectFile` 与 `loadConflictContent`）；选中行显示 `select` 底色 + 左侧 `2px accent-em` 指示条；支持键盘 `↑`/`↓`/`←`/`→`/`Enter`/`Space` 导航。
- **文件右键菜单**：
  - 冲突：`打开冲突对比视图` / 分割线 / `标记为已解决并暂存` / 分割线 / `复制相对路径`
  - 暂存：`查看差异` / 分割线 / `取消暂存更改` / 分割线 / `复制相对路径`
  - 更改：`查看差异` / 分割线 / `暂存更改` / `放弃更改…`（未跟踪文件显示 `永久删除文件…`，危险红）/ 分割线 / `复制相对路径`
- **目录右键菜单**：
  - 冲突：`标记此文件夹下冲突为已解决并暂存 (N)` / 分割线 / `复制目录路径`
  - 暂存：`取消暂存此文件夹下所有更改 (N)` / 分割线 / `复制目录路径`
  - 更改：`暂存此文件夹下所有更改 (N)` / `放弃此文件夹下所有更改 (N)…`（危险红）/ 分割线 / `复制目录路径`
- **空态**：
  - 工作区干净：`CheckCircle2` 绿色圆形图标 + `工作区干净` + 说明文字 + `查看提交图谱` 按钮（切换至 `history`）。
  - 过滤无匹配：`Search` 图标 + `未找到匹配 “{filter}” 的更改文件` + `清除筛选条件` 按钮。

### 3.5 CommitBox（顶部紧凑提交区）

源码：`src/components/CommitBox/CommitBox.tsx`

> **差异说明**：现前端采用**单个**自适应高度的多行 `textarea`（首行自动作为摘要、换行后为正文），而非分离的「标题」「正文」双输入框；同时内嵌了 `notice` 横幅与署名临时覆盖抽屉。

- **顶部栏**：标题 `提交` + 当前分支小药丸（如有）+ 右侧署名抽屉开关按钮（显示 `authorName || authorEmail || 'Git 默认署名'`；若 `identityTouched` 为真显示 `6px accent` 小圆点）。
- **冲突 / 仓库中间态保护警示条**（当 `has_conflicts || conflictCount > 0 || repo_state != 'CLEAN'` 时显示）：
  - 标题：`存在 {conflictCount || 1} 处未解决冲突` 或 `仓库处于{操作标签}中间态`（`MERGE→合并 (Merge)`、`REBASE→变基 (Rebase)`、`CHERRY_PICK→遴选 (Cherry-pick)`、`REVERT→回滚 (Revert)`）。
  - 右侧红色按钮 `中止操作`：打开 ConfirmModal（`确认中止操作` → `abortOperation()`）。
  - 该状态下禁用输入框、Amend 复选框、提交按钮、下拉菜单与一键推送按钮。
- **可折叠「提交署名」配置抽屉**（无独立强制拦截；留空时由后端回退读取 Git 配置）：
  - 状态标签：`已自定义`（`identityTouched=true`）或 `仓库默认`。
  - `重置为仓库默认` 按钮 → `resetAuthorIdentity()`（重读 `get_signature` 并复位 `identityTouched=false`）。
  - `姓名` 输入框（`留空则使用仓库 user.name`）与 `邮箱` 输入框（`留空则使用仓库 user.email`），修改即标记 `identityTouched=true`（防止同仓库刷新/checkout 覆盖手动输入）。
- **提交说明输入区**：
  - `textarea` 自适应高度：最小 `60px`、最大 `156px`（初始 2 行）；`Ctrl+Enter` / `Cmd+Enter` 触发提交（满足 `canCommit` 时）。
  - 占位符：冲突态 `请先解决所有冲突后再输入提交说明…`；Amend 态 `修改上次提交说明（Ctrl+Enter 确认 Amend）`；普通态 `提交说明（Ctrl+Enter 提交，首行建议 ≤ 50 字）`。
  - 边框颜色随首行长度变化：`≤ 50` 正常 `border`（聚焦 `accent-em`）、`51~72` 预警 `modified/70`、`> 72` 超限 `deleted`。
- **Amend 开关 + 首行字符计数器**：
  - 复选框 `修改上次提交`：当 `!repoPath || repoInfo.is_empty || !(headCommit || head_commit_sha)` 或冲突态时禁用。
  - 勾选时暂存当前草稿到 `draftBeforeAmendRef`，自动回填 `headCommit.message || headCommit.summary` 并聚焦输入框；取消勾选时恢复原草稿。
  - 右侧计数器：首行 `0..50` 显示 `{len}/50`（`faint`）；`51..72` 显示 `建议 ≤50 {len}/72`（`modified`）；`>72` 显示 `超 72 字 {len}/72`（`deleted` 粗体）。
- **轻提示横幅（`notice`）**：`success` 使用 `added-bg` / `added`；`info` 使用 `select` / `accent`；右侧 `×` 关闭。
- **底部动作按钮栏**：
  - **提交组合按钮**（`canCommit = repoPath && !isBlockedByConflict && message.trim() != '' && (amend || stagedCount > 0) && !busy`）：
    - 主按钮：普通态 `提交`（或 `提交 (N)`），Amend 态 `Amend 提交`，执行中 `提交中…`/`正在修改…`（仅在无 error 时清空输入框和 Amend 状态）。
    - 右侧下拉箭头（`28px` 宽）：展开菜单含 `提交已暂存更改 / 修改上次提交 (Amend) (Ctrl+↵)`、`一键暂存、提交并推送`、分割线、`切换修改上次提交 (Amend)`（已启用时打勾）。
  - **一键推送直达按钮**（`canQuick = repoPath && !isBlockedByConflict && !amend && message.trim() != '' && hasAnyChanges && !busy`）：
    - 文案 `一键推送`（`syncAction === 'quick'` 时显示 `推送中…` 并转圈）。
    - 行为：自动 `stageAll` → 校验暂存区非空 → `commit` → 查 `getRemotes`（无远端则提示 `提交成功，未检测到关联的远程仓库，已跳过推送`）→ 有远端则 `push`。若 `committed == true` 即清空输入框（即使推送失败也不再保留草稿）。
- **切换仓库时**：自动关闭 `amend` 与下拉菜单，清空 `draftBeforeAmendRef`。

### 3.6 DiffViewer & SplitDiffView（差异对比工作台）

源码：`src/components/DiffViewer/DiffViewer.tsx`、`src/components/DiffViewer/SplitDiffView.tsx`

- **双模式复用**：
  - `mode = 'workspace'`：绑定 store 当前 `selectedFile`、`fileDiff`、`conflictContent`，允许整文件与 Hunk 级操作。
  - `mode = 'history'`：只读预览历史提交单文件差异（由 `CommitDetailPanel` 传入 props）。
- **文件切换自动重置**（`fileSwitchKey = "{mode}::{path}::{isStaged|'history'}"` 变更时）：清空 `collapsedHunks`、关闭搜索条、清空 `searchQuery`、重置 `activeMatchIdx=0`、清空 `busyHunkIdx` 与丢弃弹窗、滚动条归零。
- **顶部工具栏**：
  - 左侧：FileCode 图标 + 面包屑（弱化目录 `muted`，加粗文件名 `13px text`；重命名显示 `← {old_path}`）+ 复制相对路径按钮（1500ms 变为 `Check 已复制`）+ 状态徽标（`M 修改`/`A 新增`/`D 删除`/`R 重命名`/`C 复制`/`U 未跟踪`/`! 冲突`）+ `workspace` 非冲突态显示 `已暂存`/`工作区` 药丸 + 非二进制时显示 `+{additions}` / `-{deletions}`。
  - 右侧（非冲突态）：
    - `行内 (Unified)` / `并排 (Split)` 段式切换（持久化 `my-git:diff-view-mode`）。
    - `自动换行` 切换按钮（WrapText）。
    - `忽略空白` 切换按钮（Space；切换后自动重新请求当前文件 Diff 与历史文件 Diff）。
    - `在差异中搜索 (Ctrl+F)` 按钮。
  - `workspace` 非冲突态额外显示整文件 `暂存文件`（`primary` 绿）或 `取消暂存` 按钮。
- **Diff 内搜索条**（`Ctrl+F` 或点击按钮唤起，`overlay` 底）：
  - 输入框 `在当前差异中查找文本… (Enter 下一个 / Shift+Enter 上一个)`（`Esc` 关闭并清空）。
  - `Aa` 区分大小写开关。
  - 命中计数：`{activeMatchIdx + 1} / {total}` 或 `0 项结果` 或 `输入关键字`。
  - `上一个 (Shift+Enter)` / `下一个 (Enter)` / `关闭 (Esc)`。
  - 若聚焦命中位于折叠的 Hunk 内，自动展开该 Hunk 并平滑滚动至命中位置；Split 视图下 `context` 行只计左侧一次以免计数翻倍，修改行左右独立计入。
- **大 Diff 截断横幅**（`activeDiff.is_truncated === true`）：
  - `modified-bg` 底、`modified/30` 边，提示 `该文件差异较大，共 {total_lines} 行，为保证界面流畅当前仅展示前 {loadedLineCount} 行（已跳过按块操作）。`
  - 按钮 `仍要加载完整 Diff` → 以 `force_full = true` 重拉 Diff。
- **Hunk 级操作条件**：`isWorkspace && selectedFile && activeDiff && !isConflicted && !is_binary && !is_truncated && status !== 'UNTRACKED'`。
  - 若 `diffIgnoreWhitespace === true`，**按钮禁用**并提示 `已开启「忽略空白」，请先关闭该选项后再执行按块操作`。
  - 已暂存文件：`取消暂存此块` → `unstageHunk(path, patch)`。
  - 未暂存文件：`暂存此块` → `stageHunk(path, patch)`；`放弃此块` → ConfirmModal → `discardHunk(path, patch)`。
  - **单 Hunk Patch 构造规则（`buildSingleHunkPatch`）**：
    - `old_start==0 && old_lines==0 && status=='ADDED'`：`new file mode 100644`、`--- /dev/null`、`+++ b/{new}`。
    - `new_start==0 && new_lines==0 && status=='DELETED'`：`deleted file mode 100644`、`--- a/{old}`、`+++ /dev/null`。
    - 其他：`diff --git a/{old} b/{new}`、`--- a/{old}`、`+++ b/{new}`。
    - 保留 `@@ ... @@` 头（若缺少则拼 `@@ -{old_start},{old_lines} +{new_start},{new_lines} @@`）。
    - 行前缀：`ADDITION→+`、`DELETION→-`、`CONTEXT→ `、无换行标记→`\ No newline at end of file`；末尾统一 `\n` 结尾。
- **Unified 渲染细节**：
  - Hunk 标题栏（`panel` 底，点击折叠/展开；恒定满宽，非换行时由单个 Hunk 正文独立横向滚动，避免长行把右侧按钮推出视野）。
  - 每行：旧行号 `44px` 右对齐 + 新行号 `44px` 右对齐（右边框 `border-muted/80`）+ 变更前缀 `20px`（`+`/`-`/` `/`\`）+ 代码正文（`12.5px` 等宽，三层高亮融合：语法着色 + 行内词级差异 + 搜索命中，允许文本选中复制）。
- **Split 渲染细节**：
  - 吸顶双栏列标题：`变更前（旧版本） OLD` / `变更后（新版本） NEW`。
  - `wordWrap=true` 时逐行 `grid-cols-2` 保证折行等高；`wordWrap=false` 时左右各自独立横向滚动、固定 `22px` 行高对齐。
  - 每侧列：行号 `44px` + 前缀 `20px` + 代码正文；空侧渲染斜纹占位格。
- **特殊空态/占位**：
  - 未选择文件：Eye 图标 + `emptyMessage || '未选择文件'` + 操作引导。
  - 加载中：Loader2 + `正在计算代码差异…`。
  - 二进制文件：Binary 图标 + `二进制文件已变更` + 说明。
  - 无 hunks：`该文件没有可显示的文本差异`（若开启忽略空白，补充提示可能仅包含空白变更）。

### 3.7 ConflictResolverPanel（内嵌三方合并冲突解决面板）

源码：内嵌于 `src/components/DiffViewer/DiffViewer.tsx`（无独立 `ConflictPanel.tsx` 文件）。

- **触发时机**：`mode === 'workspace' && activeStatus === 'CONFLICTED'`。自动带防重 `ref` 调用 `loadConflictContent(filePath)`（返回 `ConflictFileContent { path, base, ours, theirs, merged, is_binary }`）。
- **顶部冲突操作主工具栏**（`conflict-bg` 底）：
  - 状态标签：`REBASE→变基冲突`、`CHERRY_PICK→遴选冲突`、`REVERT→回滚冲突`、其他→`合并冲突`。
  - 统计：二进制显示 `二进制冲突文件`；有标记块显示 `共 N 处冲突（已选 M/N）`；无标记显示 `工作区未检测到冲突标记（可能为删除/修改冲突或已手动编辑）`。
  - 按钮组：
    - `采用当前更改 (Ours)` → `resolveConflict(path, 'OURS')`
    - `采用传入更改 (Theirs)` → `resolveConflict(path, 'THEIRS')`
    - 非二进制额外显示：`保留两者 (Both)` → `resolveConflict(path, 'BOTH')`；`自定义编辑` / `返回冲突块视图` 切换。
    - 块视图中全部块都已选择时出现主绿按钮：`保存并标记已解决` → `composeResolvedConflictText` 后调 `resolveConflict(path, 'CUSTOM', composed)`。
    - `中止合并/操作` → 打开 ConfirmModal → `abortOperation()`。
- **冲突标记解析器（`parseConflictDocument`）**：
  - 保留原文件换行符（含 `\r\n` 用 `\r\n`，否则 `\n`）与末尾换行状态。
  - 兼容标准 2-way 与 diff3 3-way：识别 `<<<<<<< label`（Ours）、可选 `||||||| ...`（Base）、`=======`（Theirs）、`>>>>>>> label`（关闭）；未闭合块降级为普通行 `common`。
- **三种子视图**：
  1. **二进制冲突占位**：Binary 图标 + 提示用户点击上方 `Ours` 或 `Theirs`。
  2. **冲突块可视化视图（默认）**：
     - 若 `conflictCount === 0 && (ours || theirs)`：渲染 `Ours` / `Theirs` 并排只读参考卡片（缺失侧显示 `（该分支中已删除此文件）`）。
     - 否则按 `common`（带行号 + 语法着色）与 `conflict` 块渲染：每个块头部显示 `冲突 #N`、`第 X 行起`、已选标签，以及按钮：`用当前`、`用传入`、`保留两者`、`查看 Base / 隐藏 Base`（仅 diff3 有 `baseLines` 时显示）、`重置`（已选时显示）。未采纳一侧以 `opacity: 0.4` 弱化。
  3. **自定义编辑视图**：
     - 工具栏快速填入：`当前 (Ours)`、`传入 (Theirs)`、`合并两者`、`还原冲突原稿`。
     - 实时检测未清理标记（正则 `/^(<{7}|={7}|>{7})/m`），命中时警示 `仍检测到未清理的冲突标记`。
     - `保存并标记已解决` → `resolveConflict(path, 'CUSTOM', customDraft)`。
     - 编辑区：等宽 `13px` 行高 `24px` 多行编辑框（禁用拼写检查）。
- **加载/缺失态**：加载中显示 `正在加载三方冲突内容…`；缺失内容显示 `尚未读取到该文件的冲突内容` + `重新读取冲突内容` 按钮。

### 3.8 CommitGraph & GraphCanvas & CommitDetailPanel

源码：`src/components/CommitGraph/CommitGraph.tsx`、`GraphCanvas.tsx`、`CommitDetailPanel.tsx`（`CommitDetailDrawer.tsx` 仅为 `CommitDetailPanel` 的兼容包装，可直接忽略）。

> **差异说明**：后端 `get_commit_history` 支持 `file_path` 文件历史过滤参数，但**现前端 UI 未暴露文件路径过滤输入框**（仅支持分支过滤、远端开关、关键词搜索）。GPUI 迁移时可在工具栏预留可选扩展位或严格按现前端 1:1 保持不加冗余控件。

#### 3.8.1 工具栏（40px）与表头（24px）
- **左侧**：
  - **分支筛选下拉**（最大宽 `200px`，显示 `全部分支` / `当前：{branch}` / `{branchName}`）：打开浮层宽 `256px`，内含 `过滤分支名…` 输入框、`全部分支`、`仅当前分支 ({branch})`、`本地分支 (N)`、`远端分支 (N)`（`graphIncludeRemotes=false` 时不列远端分支）。选中触发 `setGraphBranchFilter(branch)`（重查 `offset=0, limit=100`）。
  - **远端开关**：按钮 `远端`（`graphIncludeRemotes` 默认 `true`，开启时 `renamed-bg` 底 `renamed` 字）；点击触发 `setGraphIncludeRemotes(!v)`。
  - **定位 HEAD**：按钮 `定位 HEAD`（Crosshair 图标），查找 `repoInfo.head_commit_sha`（退回含 `is_head` ref 的提交），居中滚动并选中；未找到时触发 info notice `当前筛选视图中未找到 HEAD 提交，可尝试切换为「全部分支」或清空搜索`。
- **右侧**：
  - **后端关键词搜索框**（宽 `256px`）：占位符 `搜索 SHA、提交说明、作者…`，输入 **300ms 防抖** 触发 `setGraphSearchQuery(value)`；`Enter` 立即触发、`Esc` 清空并立即触发。
  - **计数与加载态**：`totalCommits > commits.length ? "{len} / {total}" : "{len} 提交"`（加载中附加 Spinner）。
  - **底部详情面板折叠开关**：默认展开 `showDetailPanel=true`。
- **极简表头（24px）**：`图谱`（宽 `graphWidth`） | `提交说明 / 引用`（`flex-1`） | `作者`（`112px`） | `时间`（`80px` 右对齐） | `SHA`（`78px` 右对齐）。

#### 3.8.2 GraphCanvas 几何常量与绘制算法
```rust
ROW_HEIGHT: f32 = 30.0;
LANE_WIDTH: f32 = 16.0;
LANE_OFFSET: f32 = 14.0;
NODE_RADIUS: f32 = 4.2;
MERGE_NODE_RADIUS: f32 = 4.9;
LINE_WIDTH: f32 = 1.8;
// lane 颜色周期：lane_color(lane) = palette.lanes[lane.max(0) % 8]
// graph_width(max_lane) = max(2, max_lane + 1) * LANE_WIDTH + LANE_OFFSET + 10.0
// 节点圆心坐标：x = lane * LANE_WIDTH + LANE_OFFSET; y = row * ROW_HEIGHT + ROW_HEIGHT / 2.0 - scroll_top
```
- **连线取色**：`from_lane < to_lane`（向右分出）取 `to_lane` 颜色；其余（直下或汇回）取 `from_lane` 颜色。
- **绘制顺序（3 Pass）**：
  - **Pass 1（拓扑连线，线端/拐角 round，视口垂直裁剪 `[-ROW_HEIGHT, height + ROW_HEIGHT]`）**：
    - 延迟绘制 `from_lane == 0 && to_lane == 0` 的主干直线，使其压在分支折线之上，避免主干视觉割裂。
    - 三种路径（`drawLaneConnection`）：
      1. `from_lane == to_lane` 或 `|fromX - toX| < 0.5`：垂直直线 `(fromX, fromY) → (toX, toY)`。
      2. `from_lane < to_lane`（分出）：在前 1 行内弯折 `bendY = min(toY, fromY + ROW_HEIGHT)`，`cpOffset = max(4.0, bendY - fromY) * 0.52`，三次贝塞尔 `(fromX, fromY+cpOffset) / (toX, bendY-cpOffset) → (toX, bendY)`，再垂直直下到 `(toX, toY)`。
      3. `from_lane > to_lane`（汇回）：先垂直直下到 `bendStartY = max(fromY, toY - ROW_HEIGHT)`，`cpOffset = max(4.0, toY - bendStartY) * 0.52`，再三次贝塞尔 `(fromX, bendStartY+cpOffset) / (toX, toY-cpOffset) → (toX, toY)`。
    - **悬空延续线**（父提交不在当前已加载切片内，且源节点在视口附近）：向下绘制 `endY = fromY + ROW_HEIGHT * 0.92`，颜色从 `strokeColor` 渐隐至透明。
  - **Pass 2（未提交变更虚线轨道，仅 `hasUncommittedRow` 时）**：
    - 条件：`!status.is_clean && !graphSearchQuery.trim()`。
    - 虚线 `[3, 3]`，线宽 `1.6`，色值 `modified`，从顶部空心虚线圆环（半径 `NODE_RADIUS + 0.6`，虚线 `[2.6, 2]`，先用 `canvasBg` 实心圆遮底）连接到 HEAD 节点。
  - **Pass 3（可见行节点圆点，上下各留 4 行缓冲区）**：
    - **HEAD 节点外发光环**：外实心圆（半径 `r + 3.4`，`alpha = 0.24`）+ 描边环（半径 `r + 1.8`，线宽 `1.1`，`alpha = 0.65`）。
    - **选中节点（非 HEAD）**：外实心圆（半径 `r + 2.4`，`alpha = 0.20`）。
    - **Merge 节点（`parent_shas.length > 1`）**：`canvasBg` 遮罩圆（`4.9 + 1.2`）→ 车道色外圆（`4.9`）→ `canvasBg` 内环（`4.9 - 1.75 = 3.15`）→ 车道色实心核（`1.45`）。
    - **普通节点**：`canvasBg` 遮罩圆（`4.2 + 1.15`）→ 车道色实心圆（`4.2`）；若为 HEAD 追加 `canvasBg` 中心高光圆（`1.5`）。
- **DPI 抗锯齿**：按 `min(devicePixelRatio, 3)` 缩放画布。

#### 3.8.3 虚拟列表、无限滚动、Ref 徽章与右键菜单
- **顶部「未提交变更」虚拟行**（第 0 行）：底色 `modified-bg/40`，显示 `未提交的更改` 标签与去重统计（`+{staged} 暂存`、`~{unstaged} 修改`、`?{untracked} 未跟踪`、`!{conflicted} 冲突`），右侧 `前往源代码管理 →`；单击切换至 `changes` 视图。
- **Ref 徽章归一化规则（`normalizeCommitRefs`）**：
  - 顺序：`head-branch` / `detached-head` → 其他本地分支 → 远端分支 → 标签（按类型+名称去重）。
  - 同时存在 `HEAD` 与当前本地分支时合并为单个药丸：`[● {currentBranch} ↑ahead ↓behind]`，背景直接使用当前节点 `laneColor`、白字粗体（ahead/behind 内嵌 `rgba(0,0,0,0.20)`）。
  - 游离 HEAD：`modified-bg` 底、`modified` 字、`modified/55` 边框，文本 `HEAD`。
  - 远端分支：`renamed-bg` 底、`renamed` 字、`renamed/40` 边框，带 Globe 图标。
  - 标签：`modified-bg` 底、`modified` 字、`modified/40` 边框，带 Tag 图标。
  - 其他本地分支：`panel` 底、`text` 字、边框 `laneColor @ 44%`（hex `70`），带 GitBranch 图标。
- **提交行交互**：
  - 单击选中提交（触发 `selectCommit` 加载详情并默认选中第一个变更文件 Diff）。
  - 双击选中并强制展开底部 `CommitDetailPanel`。
  - 行尾短 SHA 药丸按钮：点击阻止冒泡，复制完整 SHA，1500ms 显示绿色 `Check` 并弹 notice。
  - 键盘导航（列表聚焦且无弹窗时）：`↑`/`↓`/`Home`/`End` 切换并滚动定位。
- **触底无限滚动分页**：距尾部 `< 15` 行且 `commitsHasMore && !commitsLoadingMore && !commitsLoading` 时自动调用 `loadMoreCommits(100)`（注：`useGitStore.loadMoreCommits` 默认参数 200，`CommitGraph` 传入 100）。底部 `34px` 状态条显示：`加载更多提交中…` / `加载更多历史提交` 按钮 / `已显示全部 {len} 个提交`。
- **空态与筛选重置**：加载中转圈 `正在加载提交图谱…`；空结果提示 `暂无提交历史记录` 或 `未找到匹配 “{query}” 的提交记录` 并提供 `重置筛选条件` 按钮。
- **提交行右键菜单（12 项，最小宽 `228px`）**：
  1. `检出此提交 (游离 HEAD)` → `checkoutCommit(sha)`
  2. `从此提交创建分支…` → 弹窗（校验：非空且不含空格 `/\s/`；含 `创建后立即检出切换到该分支` 默认勾）→ `createBranchAt`
  3. `在此创建标签 (Tag)…` → 弹窗（校验：非空且不含空格；含可选附注多行文本）→ `createTag`
  4. — 分割线 —
  5. `遴选此提交 (Cherry-pick)` → `cherryPickCommit(sha)`（有冲突自动切至 `changes`）
  6. `还原此提交 (Revert)` → `revertCommit(sha)`（有冲突自动切至 `changes`）
  7. `重置当前分支到此提交 (Soft)` → `resetToCommit(sha, 'SOFT')`
  8. `重置当前分支到此提交 (Mixed)` → `resetToCommit(sha, 'MIXED')`
  9. `重置当前分支到此提交 (Hard)…`（危险红）→ **ConfirmModal 强确认**（标题 `确认硬重置 (git reset --hard)`，警示硬重置不可逆）→ `resetToCommit(sha, 'HARD')`
  10. — 分割线 —
  11. `复制完整 SHA`
  12. `复制短 SHA`
  13. `复制提交说明`

#### 3.8.4 CommitDetailPanel（底部联动检视面板）
- 水平 `ResizableSplit`（左 `340px`，min `250px`，max `560px`，对向 min `280px`）。
- **未选中提交空态**：`在上方提交图谱中选择任意提交以检视详情与历史差异`。
- **左栏（元信息 + 历史变更文件树）**：
  1. 元信息摘要：
     - 短 SHA 复制按钮（1500ms `Check` 反馈）+ `合并提交` 徽章（多父时显示）+ 右侧关闭下栏 `×` 按钮。
     - 提交标题（首行粗体 `13px`，可选中）；若有多行正文显示 `展开完整提交说明（N 行）` / `收起提交正文`（切换提交自动收起）。
     - 作者首字母圆形头像（`24×24px` 6 色哈希）+ 作者名 + `<email>` + 相对时间 + 绝对时间（`YYYY-MM-DD HH:mm:ss`）+ 若提交者与作者不同显示 `· 提交者：{committerName}`。
     - 父提交区：无父提交显示 `初始提交（无父提交）`；单父提交显示跳转药丸 `↳ {sha[..7]}`；**多父合并提交**显示 `父1 ({sha[..7]})`、`父2 ({sha[..7]})` 等切换按钮（当前激活项 `accent-em` 底白字，调用 `setCommitParentIndex(idx)`）及右侧独立 `↗` 跳转定位按钮（在图谱中定位至该父提交）。
  2. 变更文件工具栏（`32px`）：`变更文件` + 数量徽标 + `+total_additions -total_deletions` + 路径过滤开关（展开后支持 `Esc` 清空收起）+ Tree/List 切换（共享 `my-git:file-view-mode`）+ 全部展开/折叠。
  3. 变更文件树（复用 `FileTree`，二进制文件行尾显示 `BIN` 徽标，文本文件显示 `+add -del`；切换提交时自动清空文件过滤）。
  4. **历史文件右键菜单**：`复制文件路径`、`复制重命名前路径`（仅 `old_path` 存在时）、分割线、`强制加载完整文件差异`（`forceFull: true`）。
- **右栏**：直接复用 `DiffViewer`（`mode="history"`），空提示 `在左侧选择变更文件以查看历史差异`。

### 3.9 Common 公共组件

| 组件 | 核心规格 |
|---|---|
| `ConfirmModal` | 遮罩 `rgba(0,0,0,0.55)`；卡片最大宽 `448px`、`overlay` 底、`border` 边、圆角 `8px`；支持 `title`、`description`、`fileList`（最大高 `144px` 等宽滚动清单）、`warningBanner`（传 `null` 隐藏，省略且 `isDestructive=true` 时显示默认不可逆警告）、`confirmText`（默认 `确认永久丢弃`）、`cancelText`（默认 `取消`）；**打开时默认聚焦「取消」按钮**防误按 Enter；支持 `Esc` 与点击遮罩关闭。 |
| `ContextMenu` | Portal 顶层挂载；最小宽默认 `188px`（Graph 为 `228px`、详情文件为 `176px`）；弹出后测量真实尺寸，距视口边缘留 `8px`，右/下溢出时自动向左/向上翻转；支持 `separator`、`icon`、`shortcut`、`danger`、`disabled`；高亮态普通项为 `accent-em` 底白字，危险项为 `deleted-bg` 底 `deleted` 字；支持 `↑`/`↓`/`Enter`/`Esc`、外部点击、窗口 resize/blur/scroll 自动关闭。 |
| `ErrorAlert` | 位于 `Header` 下方、主工作区上方；`deleted-bg` 底、`deleted/35` 底边；显示 AlertCircle 图标 + `{error.code}` 等宽药丸 + `{error.message}` + 若有 `details` 显示可展开 `详情` 按钮（展开区 `max-h-32` 等宽 `pre`，允许选中复制）；右侧复制按钮（格式：`[CODE] message\ndetails`）与关闭 `×`（同时重置展开态）。 |
| `NoticeBanner` | **说明**：现前端无独立全局浮动 Toast 组件，轻提示 `notice: { kind: 'success' \| 'info', message }` 渲染在 **`CommitBox`** 内部。**GPUI 迁移建议**：除保留 `CommitBox` 内提示外，在 `history` 视图也应显示全局右下角自动消失 Toast（3s），否则在图谱视图点击复制 SHA / 定位 HEAD 等提示在现前端实际上不可见（需切回 `changes` 才能看到）。 |
| `ResizableSplit` | 支持水平/垂直方向、`primary='first' \| 'second'`、默认/最小/最大/对向最小像素约束、1px 边框线 + 7px 隐形拖拽热区 + 悬浮/拖拽 `accent-em` 2px 指示条、双击恢复默认、可选持久化键与 `collapsed` 折叠态。 |
| `FileTree` | 见 [3.4](#34-statuspanel工作区变动面板) 与 [5.1](#51-filetreets文件树与-compact-folders-引擎)。 |

---

## 4. 全局快捷键表

> `mod` = Windows/Linux 为 `Ctrl`，macOS 为 `Cmd`；`isEditableTarget` 判定：`INPUT`、`TEXTAREA`、`SELECT` 或 `isContentEditable`。

| 组合键 | 作用域 | 作用 | 输入框聚焦规避规则 |
|---|---|---|---|
| `mod + B` | 全局 | 折叠/展开左侧 `Sidebar` | 在可编辑元素内**忽略** |
| `mod + 1` | 全局 | 切换至 `源代码管理 (changes)` 视图 | 在可编辑元素内**忽略** |
| `mod + 2` | 全局 | 切换至 `提交图谱 (history)` 视图 | 在可编辑元素内**忽略** |
| `F5` 或 `mod + Shift + R` | 全局 | 刷新状态与提交历史（`refreshStatus` + `loadCommits(100, 0)`） | **不规避**（仅当 `repoPath` 为空时忽略） |
| `mod + Enter` | `CommitBox` 输入框 | 执行提交（Ordinary 或 Amend，满足 `canCommit` 时） | 仅在提交框内生效 |
| `mod + F` | `DiffViewer`（非冲突且已选文件） | 唤起并聚焦/全选 Diff 内搜索条 | 在**其他** `INPUT`/`TEXTAREA` 内忽略；在 Diff 搜索框本身内保留全选 |
| `Enter` / `Shift + Enter` | Diff 搜索输入框 | 跳转下一个 / 上一个搜索命中 | 仅搜索框聚焦时生效 |
| `Esc` | 弹窗/下拉/右键菜单/内联表单/筛选框/搜索条 | 关闭当前浮层或清空当前过滤/搜索输入 | 按当前激活浮层优先消费 |
| `↑` / `↓` / `←` / `→` / `Enter` / `Space` | `FileTree` 聚焦 | 移动选中行 / 折叠展开目录 / 选中文件 | 仅文件树本身聚焦时生效 |
| `↑` / `↓` / `Home` / `End` | `CommitGraph` 列表聚焦 | 切换选中提交并滚动定位 | 在 `INPUT`/`TEXTAREA` 内或弹窗打开时**忽略** |
| `↑` / `↓` / `Enter` | `ContextMenu` 打开 | 在可用菜单项间循环高亮并确认执行 | 仅菜单打开时生效 |

---

## 5. 纯前端工具算法规格（Rust 翻译蓝本）

### 5.1 `fileTree.ts`（文件树与 Compact Folders 引擎）

源码：`src/utils/fileTree.ts`

1. **核心数据结构**：
   - `FileTreeItemInput`：`path`, `old_path: Option<String>`, `status: FileDeltaStatus`, `is_staged: Option<bool>`, `additions/deletions/is_binary`
   - `FileTreeNode<T>`：`Dir(FileTreeDirNode<T>) | File(FileTreeFileNode<T>)`
   - `FileTreeDirNode<T>`：`id = "dir:{current.fullPath}"`, `name`（压合后用 `/` 拼接）, `full_path`, `segments: Vec<String>`, `children: Vec<FileTreeNode<T>>`, `file_count: usize`, `leaf_paths: Vec<String>`, `depth: usize`
   - `FileTreeFileNode<T>`：`id = "file:{item.path}:{1|0}"`, `name`, `dir_path`, `full_path`（保留原始 `item.path`）, `item: T`, `depth: usize`
2. **路径规范化与拆解**：
   - `normalize_tree_path(raw)`：将 `\` 转为 `/`；移除开头的 `./+`；移除首尾所有 `/`。
   - `split_file_path(raw)`：取最后一个 `/` 切分为 `(dir_path, file_name)`；对 `file_name` 取最后一个 `.`（要求位置 `> 0`，即 `.gitignore` 无扩展名），转小写为 `ext`。
3. **自然比较器（`natural_compare`）**：忽略 ASCII/Unicode 大小写，且数字段按数值比较（如 `item2.ts < item10.ts`）。
4. **预过滤（`filter_file_items`）**：关键字 `trim().to_lowercase()`，命中条件：`item.path` 或 `item.old_path` 包含关键字（子串匹配）。
5. **构树与 Compact Folders 算法（`build_file_tree`）**：
   - 步骤 1：用过滤后条目构建原始多叉树（按 `normalize_tree_path(item.path)` 切分非空段逐级建 `dirs` HashMap，末端入 `files`）。
   - 步骤 2：递归 `finalize_dir(dir, depth)`：
     - 若 `compact_folders == true`，执行 `while current.files.is_empty() && current.dirs.len() == 1`：将该唯一子目录名推入 `compacted_segments`，指针下移 `current = only_child`。
     - 注意：一旦目录同时有直属文件和子目录，或有 ≥2 个子目录，**立即停止压合**。
     - 排序：`child_dirs` 与 `child_files` 各自按 `natural_compare` 升序排列；**目录永远排在文件之前**。
     - 深度：子目录与直属文件统一写入压合后的真实 `depth + 1`（顶层为 `0`）。
     - `leaf_paths`：按排序顺序先收集所有子目录 `leaf_paths`，再追加本层直属文件 `full_path`。
6. **辅助函数**：
   - `collect_all_dir_ids(nodes)`：先序收集全部目录 `id`（供一键折叠）。
   - `collect_descendant_paths(dir)`：直接克隆 `dir.leaf_paths`（供目录级暂存/放弃）。
   - `flatten_visible_tree(nodes, collapsed_dirs)`：先序遍历；遇目录且不在 `collapsed_dirs` 中则递归展开。

### 5.2 `inlineDiff.ts`（词级行内差异与并排对齐构造器）

源码：`src/utils/inlineDiff.ts`

1. **性能熔断常量**：
   - `MAX_INLINE_LINE_LENGTH = 500`（字符数，单行超限返回 `None`）
   - `MAX_INLINE_TOKENS = 180`（裁剪前后缀后的中间段 Token 数，超限返回 `None`）
   - `MAX_INLINE_BLOCK_LINES = 60`（连续 DELETION 块或连续 ADDITION 块行数超限跳过词级比对）
   - **相似度熔断阈值**：当 `max(old_non_space_len, new_non_space_len) >= 6` 且 `matched_non_space_chars / max_non_space_len < 0.22` 时返回 `None`（保留整行柔和底色，避免刺眼碎高亮）。
2. **行预处理**：
   - `strip_line_ending(s)`：仅去掉末尾单个 `\r\n` / `\n` / `\r`（保留前导缩进与行尾空格）。
   - `is_no_newline_marker(line)`：`old_lineno.is_none() && new_lineno.is_none() && content.trim_start().starts_with("\\ No newline")`。
3. **词法分片正则**：`[ \t]+|[A-Za-z0-9_$\u4e00-\u9fff]+|[^\sA-Za-z0-9_$\u4e00-\u9fff]`（连续空白 | 标识符/数字/CJK 汉字 | 单个标点符号）。
4. **单行词级差异（`compute_inline_diff`）**：
   - 若 `old_text == new_text`，直接返回整行 `changed: false`。
   - 超长检查 → 分片 → 裁剪最长公共 Token 前缀 `prefix_len` 与最长公共 Token 后缀 `suffix_len`（不重叠）。
   - 若中间段 `mid_old.len() > 180 || mid_new.len() > 180` 返回 `None`。
   - 使用一维扁平 `Vec<i32>`（尺寸 `(m+1) * (n+1)`）逆序填充 LCS 动态规划表。
   - 正向回溯（相等优先推进；否则 `dp[i+1, j] >= dp[i, j+1]` 时标旧段 `changed=true` 并 `i+=1`，否则标新段 `changed=true` 并 `j+=1`），同时累加已匹配非空白字符数。
   - 相似度校验（`>= 6 && ratio < 0.22` 返回 `None`）。
   - 合并相邻相同 `changed` 标记的 `InlineSegment`。
5. **Unified Hunk 映射（`compute_hunk_inline_diff_map`）**：
   - 扫描连续 `DELETION` 块 + 紧邻连续 `ADDITION` 块；若两块均非空且各自 `<= 60` 行，按索引逐对配对 `0..min(dels.len(), adds.len())` 计算 `compute_inline_diff`，结果存入 `HashMap<usize, Vec<InlineSegment>>`（key 为行在 `hunk.lines` 的索引）。
6. **Split 对齐行构造（`build_split_rows`）**：
   - `CONTEXT` → `kind: Context`, 左右同引用，索引相同。
   - 连续 `DELETION` + 紧邻连续 `ADDITION` → 逐行配对 `0..max(dels.len(), adds.len())`：双有为 `Modified`（两块均 `<= 60` 时附词级 segments）；仅旧为 `Deleted`（右 `None`）；仅新为 `Added`（左 `None`）。
   - 孤立 `ADDITION` → `kind: Added`（左 `None`）。

### 5.3 `syntaxHighlight.ts`（轻量词法着色与三层区间融合器）

源码：`src/utils/syntaxHighlight.ts`

1. **枚举定义**：
   - `SyntaxLanguage`（15 种）：`TypeScript`, `JavaScript`, `Rust`, `Python`, `Go`, `Json`, `Css`, `Html`, `Markdown`, `Toml`, `Yaml`, `Shell`, `Sql`, `CLike`, `Plain`。
   - `SyntaxTokenType`（8 种）：`Plain`, `Comment`, `String`, `Keyword`, `Number`, `Type`, `Property`, `Punctuation`。
2. **熔断阈值**：`MAX_HIGHLIGHT_LINE_LENGTH = 1000`（超长整行返回单个 `Plain` Token）。
3. **语言推断（`detect_language`）**：
   - 特殊文件名：`dockerfile` / `makefile` → `Shell`；`cargo.lock` → `Toml`。
   - 扩展名映射：`ts/tsx/mts/cts→TS`、`js/jsx/mjs/cjs→JS`、`rs→Rust`、`py/pyi→Python`、`go→Go`、`json/jsonc→Json`、`css/scss/less→Css`、`html/htm/xml/svg/vue→Html`、`md/mdx→Markdown`、`toml/ini/cfg→Toml`、`yaml/yml→Yaml`、`sh/bash/zsh/ps1→Shell`、`sql→Sql`、`c/h/cpp/cc/hpp/java/kt/cs/swift→CLike`、其余 `Plain`。
4. **单行词法扫描器**（全部 O(N) 线性无回溯，相邻同类型自动合并）：
   - `Json`：`//` 注释、双引号字符串（向后跳过空白若紧跟 `:` 则为 `Property`，否则 `String`）、数字、`true/false/null` 关键字、标点 `{}[],:`。
   - `Markdown`：前导 `#{1,6} ` → 整行 `Keyword`；```` ``` ```` 或 `>` 开头 → 整行 `Comment`；行内反引号 → `String`；`[`/`]` → `Type`。
   - `Toml`/`Yaml`：`#` 开头整行 `Comment`；TOML `[section]` → `Type`；在引号/注释外找首个分隔符（TOML `=` / YAML `:`），左侧为 `Property`；值侧识别 `#` 注释、引号串、数字、`true/false/null/yes/no` 关键字。
   - `Html`：`<!-- ... -->` 注释；`<` 后可选 `/` 或 `!`、标签名 `Keyword`、标签内属性 `Property`、`=`/`/` 为 `Punctuation`、属性值字符串 `String`。
   - `Css`：`/* ... */` 与 `//` 注释、引号串、`@xxx` 为 `Keyword`、`#xxx` 为 `Number`、数字（含单位）、标识符若 `--` 开头或跳过空格后跟 `:` 则 `Property`、标点 `{}:;,()`。
   - **通用代码（TS/JS/Rust/Python/Go/Shell/SQL/CLike）**：
     - 注释：TS/JS/Rust/Go/CLike 认 `//` 与 `/*...*/`；Python/Shell 认 `#`；SQL 认 `--`。
     - 装饰器/属性：Python/TS/JS `@xxx` → `Type`；Rust `#[` / `#![` 至行尾 → `Type`。
     - 字符串：`"`；TS/JS/Go/Shell 额外允许 `` ` ``；**Rust 单引号特殊处理**：先判 `'x'`/`'\x'` 为字符字面量 `String`，否则 `'ident` 判为生命周期 `Type`。
     - 数字：支持 `0x/0b/0o` 前缀、下划线、小数、科学计数法、Rust 数值后缀与 CSS 单位（`[a-zA-Z%]`）。
     - 标识符：Rust 后紧跟 `!` 识别为宏 `Type`；SQL 转大写查关键字；关键字表命中 → `Keyword`；内置类型表命中或满足 `is_pascal_case_type`（首字母大写且至少含 1 个小写字母，排除全大写常量）→ `Type`。
     - 标点：`{}[](),;`。
   - 各语言关键字集合与内置类型集合完整见 `src/utils/syntaxHighlight.ts#L141-L227`（建议 Rust worker 直接对照原表常量拷贝翻译）。
5. **搜索命中查找（`find_line_search_ranges`）**：
   - 非重叠顺序子串搜索（注意 Rust 中须用字符/UTF-8 边界索引，避免大小写折叠改变字节长度导致切片 panic！），输出 `SearchMatchRange { start, end, match_key: "{key_prefix}:{occurrence}" }`。
6. **三层高亮融合算法（`compose_decorated_runs`）**：
   - 快速路径：既无 `inline_segments` 也无 `search_ranges` 时直接映射 `syntax_tokens`。
   - 否则将 `0`、`text.len()`、所有 syntax span 起止点、inline span 起止点、search range 起止点全部收集入有序去重数组 `cuts`。
   - 对每个相邻区间 `[cuts[c], cuts[c+1])` 使用三指针单调推进查出对应的 `(token_type, inline_changed, match_key, is_active_match)`，输出扁平 `Vec<DecoratedRun>`（渲染时同一 `match_key` 跨多个 run 只在首个碎片挂滚动锚点）。

---

## 6. 核心状态机、异步联动与后端调用清单

### 6.1 竞态防护序号

`useGitStore` 维护 6 个模块级单调递增序号，**异步返回时若 `req_id != current_seq` 必须静默丢弃结果**：

| 序号变量 | 保护动作 |
|---|---|
| `openRepoReqSeq` | `openRepo`（防止快速切换仓库时旧仓库结果覆盖新仓库） |
| `fileDiffReqSeq` | `selectFile` → `get_file_diff`（传入 `None` 时也自增以作废在途请求） |
| `commitHistoryReqSeq` | `loadCommits` / `loadMoreCommits` / 过滤 / 搜索 |
| `commitDetailReqSeq` | `selectCommit` → `get_commit_details` |
| `commitFileDiffReqSeq` | `selectCommitFile` → `get_commit_file_diff` |
| `conflictReqSeq` | `loadConflictContent` → `get_conflict_content` |

此外 `refreshStatus`、`loadTags`、`loadStashes`、`loadStashFiles` 返回时校验 `current_repo_path == captured_repo_path`。

### 6.2 操作 → 状态刷新矩阵

| Store Action | 核心调用 | 成功后立即刷新 | 视图/选中/提示联动 |
|---|---|---|---|
| `openRepo(path)` | 并行 `open_repository`、`get_branches`、`get_status`、`get_signature`（容错） | 选中首个变动文件（冲突优先）；并行 `loadCommits(100,0)`、`loadStashes()`、`loadTags()`；启动 `watch_repository` | 切仓库时重置 `identityTouched=false`、`graphBranchFilter=null`、`graphSearchQuery=''`、`stashFilesMap={}`；写入 `repositories` 历史（置顶去重上限 100） |
| `removeRepository(path)` | 纯状态 | 若删的是当前仓库且剩余 >0 → `openRepo(rest[0])`；否则 `unwatch_repository` 并清空全部仓库数据 | 回到 `WelcomeView` |
| `scanWorkspace(root, 3)` | `scan_repositories` | 合并去重至 `repositories` 并持久化；若当前无 `repoInfo` 且找到 ≥1 个仓库 → `openRepo(dedup[0])` | — |
| `refreshStatus(silent)` | 并行 `get_status`、`get_branches`、`open_repository`（容错） | 按 `findMatchingStatusFile` 重选当前文件（先原区匹配，再跨区兜底，否则 `pickFirstAvailableFile`） | `silent=true` 时吞掉错误不弹横幅 |
| `stageFiles`/`unstageFiles`/`stageAll`/`unstageAll`/`discardChanges` | 对应 staging 命令（直接返回新 `RepoStatus`） | 更新 `status` 并自动重选文件（`stage*` 偏好 `is_staged=true` 找同名，`unstage*` 偏好 `false`） | 失败设置 `error` |
| `stageHunk`/`unstageHunk`/`discardHunk` | 对应 hunk 命令 | 更新 `status` 并重选当前文件（重新拉取 Diff） | 失败设置 `error` |
| `resolveConflict` | `resolve_conflict` | 置 `conflictContent=null`，再调 `refreshStatus(silent:true)` | notice(success): `已解决冲突并暂存：{filePath}` |
| `abortOperation` | `abort_operation` | 置 `conflictContent=null`，再 `refreshStatus(silent:true)` + `loadCommits(100,0)` | notice(info): `已中止当前合并/变基操作并还原工作区` |
| `createCommit` | `commit` | **立即更新** `repoInfo.head_commit_sha`、`is_empty=false`、`repo_state='CLEAN'` 与 `repositories` 缓存；并行 `refreshStatus(silent:true)` + `loadCommits(100,0)` | 前置校验：`has_conflicts` → `MERGE_CONFLICT`；`!amend && staged==0` → `EMPTY_INDEX`；`!message.trim()` → `EMPTY_COMMIT_MESSAGE` |
| `quickCommitAndPush` | `stage_all` → `commit` → `get_remotes` → 可选 `git_push` | 提交后立即更新 `head_commit_sha` + `refreshStatus(silent:true)` + `loadCommits(100,0)`；push 成功后再次刷新 `loadCommits` + `refreshStatus` | 无远端 → notice(info) 跳过推送；push 失败 → `error` 保留 `committed: true`；成功 → notice(success) |
| `checkoutBranch` / `checkoutCommit` | 对应命令 | `openRepo(repoPath)` 全量刷新 | notice(info) |
| `createBranch` / `createBranchAt` / `renameBranch` | 对应命令 | `openRepo(repoPath)` 全量刷新 | notice(success) |
| `deleteBranch` | `delete_branch` | `get_branches` + `loadCommits(100,0)` | **失败时向上 rethrow** 供 `Sidebar` 捕获 `BRANCH_NOT_MERGED` 触发二段 `-D` 确认 |
| `mergeBranch` / `cherryPickCommit` / `revertCommit` | 对应命令 | `openRepo(repoPath)` 全量刷新 | 若 `res.has_conflicts`：**自动切换 `activeView='changes'`** 并弹 notice(info)；否则 notice(success) |
| `resetToCommit` | `reset_to_commit` | `openRepo(repoPath)` 全量刷新 | notice(info) |
| `createTag` / `deleteTag` | 对应命令 | 并行 `loadTags()` + `loadCommits(100,0)` | notice(success / info) |
| `pushRepo` | `git_push` | 并行 `loadCommits(100,0)` + `refreshStatus(silent:true)` | notice(success) |
| `pullRepo` | `git_pull` | `openRepo(repoPath)` 全量刷新 | notice(success) |
| `fetchRepo` | `git_fetch` | `get_branches` + 并行 `loadCommits(100,0)` + `loadTags()` | notice(info) |
| `stashSave` / `stashPop` | 对应命令 | 并行 `refreshStatus(silent:true)` + `loadStashes()` | notice(success) |
| `stashApply` | `stash_apply` | `refreshStatus(silent:true)` | notice(success) |
| `stashDrop` | `stash_drop` | `loadStashes()` | notice(info) |
| `setDiffIgnoreWhitespace` | 纯状态 + 重拉 | 若有 `selectedFile` 重调 `selectFile`；若有 `selectedCommitFilePath` 重调 `selectCommitFile` | — |

> 注：`loadStashes()` 成功后会清空 `stashFilesMap`（因索引已可能重排），防止展开旧储藏显示错误文件清单。`loadCommits` 非 append 且返回非空、且当前无 `selectedCommit` 时，自动调用 `selectCommit(nextCommits[0])`。

### 6.3 文件监听与窗口聚焦防抖规则

1. **后端文件监听（`crates/my-git-core/src/watcher.rs` / 原 `src-tauri/src/git/watcher.rs`）**：
   - 后台轮询线程间隔：`700ms`（分片 `100ms` 检查 `stop_flag` 以便瞬时停止）；变更防抖合并间隔：`300ms`。
   - 忽略高频目录：`.git`、`node_modules`、`target`、`dist`、`build`、`.next`、`.nuxt`、`__pycache__`、`.venv`、`venv`、`.idea`、`.vscode`；单次最多扫描 `15_000` 个条目。
   - 事件载荷：`RepoChangedEvent { repo_path: String, kind: 'workdir' | 'index' | 'refs' | 'all', timestamp: u64 }`（原 Tauri 事件名 `git://repo-changed`，GPUI 改为无框架回调推送）。
2. **前端监听消费防抖（`startWatchingRepo`）**：
   - 校验 `evt.repo_path == current_repo_path`（不匹配直接忽略）。
   - 将 `evt.kind` 累加进集合 `pendingWatchKinds`，重置 **`350ms` 防抖定时器**。
   - 定时器触发时：取出并清空 `pendingWatchKinds`；**若当前 `loading || syncLoading` 则直接跳过本次**（由在途操作自身收尾刷新）。
   - 否则：始终静默调用 `refreshStatus(silent: true)`；**若集合包含 `'refs'` 或 `'all'`**，额外并行调用：
     - `loadCommits(max(100, commits.len()), 0)`
     - `loadTags()`
     - `loadStashes()`
3. **窗口重新聚焦静默刷新（`App.tsx`）**：
   - 节流间隔 **`1500ms`**（`now - lastFocusRefreshRef < 1500` 直接忽略）。
   - 条件：`repoPath && repoInfo && !loading && !syncLoading` → 调用 `refreshStatus(silent: true)`。

### 6.4 错误码与规范化规则

全部 19 个 `GitErrorCode`（序列化 `SCREAMING_SNAKE_CASE`）：

`REPO_NOT_FOUND` | `INVALID_GIT_REPO` | `INVALID_PATH` | `INDEX_LOCKED` | `EMPTY_INDEX` | `EMPTY_COMMIT_MESSAGE` | `FILE_NOT_FOUND` | `FILE_LOCKED` | `COMMIT_NOT_FOUND` | `BRANCH_NOT_FOUND` | `BRANCH_NOT_MERGED` | `MERGE_CONFLICT` | `TAG_EXISTS` | `DIRTY_WORKTREE` | `OPERATION_IN_PROGRESS` | `GIT2_ERROR` | `IO_ERROR` | `TIMEOUT` | `UNKNOWN`

`GitError` 结构：`{ code: GitErrorCode, message: String, details: Option<String> }`。在 GPUI 中直接接收 `Result<T, my_git_core::error::GitError>` 即可，无需 `normalizeGitError` 弱类型兜底。

### 6.5 完整后端命令与 UI 动作映射表

> 命令来源：`src-tauri/src/commands/*.rs`（阶段 1 后逻辑位于 `crates/my-git-core/src/*`）。`spawn_blocking` 异步错误统一包装为 `GitErrorCode::Unknown, "异步任务执行失败"`。

| # | 后端命令名 | 入参（名称: 类型 = Rust 端默认值） | 返回值 | 触发它的 UI 动作 / Store 函数 |
|---|---|---|---|---|
| 1 | `scan_repositories` | `root_path: String`, `max_depth: Option<u8> = 3` | `Vec<RepositoryInfo>` | Welcome/Header「扫描工作区」「重新扫描工作区」→ `scanWorkspace` |
| 2 | `watch_repository` | `repo_path: String` | `()` | `openRepo` 成功后启动后台监听 |
| 3 | `unwatch_repository` | 无 | `()` | `removeRepository` 删空最后仓库 / 应用退出 |
| 4 | `open_repository` | `repo_path: String` | `RepositoryInfo` | Welcome 卡片/手动输入、Header 切换、各操作刷新 → `openRepo` / `refreshStatus` |
| 5 | `get_branches` | `repo_path: String` | `BranchList` | `openRepo`、`refreshStatus`、`deleteBranch`、`fetchRepo` |
| 6 | `get_signature` | `repo_path: String` | `RepoSignature` | `openRepo`、CommitBox「重置为仓库默认」→ `resetAuthorIdentity` |
| 7 | `get_status` | `repo_path: String` | `RepoStatus` | `openRepo`、`refreshStatus` |
| 8 | `stage_files` | `repo_path: String`, `paths: Vec<String>` | `RepoStatus` | StatusPanel 文件/目录/冲突 `+`/`✓`/右键、DiffViewer「暂存文件」 |
| 9 | `stage_all` | `repo_path: String` | `RepoStatus` | StatusPanel「更改」组头 `+`（无冲突时）、`quickCommitAndPush` |
| 10 | `unstage_files` | `repo_path: String`, `paths: Vec<String>` | `RepoStatus` | StatusPanel 文件/目录 `-`/右键、DiffViewer「取消暂存」 |
| 11 | `unstage_all` | `repo_path: String` | `RepoStatus` | StatusPanel「暂存的更改」组头 `-` |
| 12 | `discard_changes` | `repo_path: String`, `paths: Vec<String>` | `RepoStatus` | StatusPanel 文件/目录/全组 `↺`（ConfirmModal 确认后） |
| 13 | `stage_hunk` | `repo_path: String`, `file_path: String`, `patch: String` | `RepoStatus` | DiffViewer / SplitDiffView「暂存此块」 |
| 14 | `unstage_hunk` | `repo_path: String`, `file_path: String`, `patch: String` | `RepoStatus` | DiffViewer / SplitDiffView「取消暂存此块」 |
| 15 | `discard_hunk` | `repo_path: String`, `file_path: String`, `patch: String` | `RepoStatus` | DiffViewer / SplitDiffView「放弃此块」（ConfirmModal 确认后） |
| 16 | `get_file_diff` | `repo_path: String`, `file_path: String`, `staged: bool`, `ignore_whitespace: Option<bool> = false`, `force_full: Option<bool> = false` | `FileDiff` | StatusPanel 选中文件、DiffViewer 忽略空白/强制加载完整 Diff |
| 17 | `get_commit_file_diff` | `repo_path: String`, `commit_id: String`, `file_path: String`, `parent_index: Option<usize> = None`, `ignore_whitespace: Option<bool> = false`, `force_full: Option<bool> = false` | `FileDiff` | CommitDetailPanel 选中历史文件/右键强制加载/忽略空白 |
| 18 | `commit` | `repo_path: String`, `message: String`, `author_name: Option<String>`, `author_email: Option<String>`, `amend: Option<bool> = false` | `CommitNode` | CommitBox「提交」「Amend 提交」「一键推送」（`Ctrl+Enter`） |
| 19 | `get_commit_history` | `repo_path: String`, `limit: Option<usize> = 50`（前端默认传 `100`）, `offset: Option<usize> = 0`, `branch: Option<String>`, `include_remotes: Option<bool> = true`, `search: Option<String>`, `file_path: Option<String>`（前端未暴露） | `CommitHistoryPage` | `openRepo`、Header/F5 刷新、CommitGraph 分支/远端/搜索/触底加载 |
| 20 | `get_commit_details` | `repo_path: String`, `commit_id: String`, `parent_index: Option<usize>` | `CommitDetail` | CommitGraph 选中提交、CommitDetailPanel 切换 `父1/父2` |
| 21 | `get_conflict_content` | `repo_path: String`, `file_path: String` | `ConflictFileContent` | StatusPanel 点击冲突文件、ConflictResolverPanel「重新读取冲突内容」 |
| 22 | `resolve_conflict` | `repo_path: String`, `file_path: String`, `strategy: ConflictStrategy`, `custom_content: Option<String>` | `RepoStatus` | ConflictResolverPanel `Ours`/`Theirs`/`Both`/`保存并标记已解决` |
| 23 | `abort_operation` | `repo_path: String` | `RepoStatus` | CommitBox / ConflictResolverPanel「中止操作」（ConfirmModal 确认后） |
| 24 | `checkout_branch` | `repo_path: String`, `branch_name: String` | `String` | Sidebar 本地/远端分支单击或右键 |
| 25 | `checkout_commit` | `repo_path: String`, `commit_id: String` | `String` | Sidebar 标签右键「检出标签指向的提交」、CommitGraph 右键「检出此提交」 |
| 26 | `create_branch` | `repo_path: String`, `branch_name: String`, `checkout: Option<bool> = true`, `start_point: Option<String>` | `String` | Sidebar 新建分支表单/分支右键/标签右键、CommitGraph 弹窗 |
| 27 | `rename_branch` | `repo_path: String`, `old_name: String`, `new_name: String` | `String` | Sidebar 分支右键「重命名分支…」内联表单 |
| 28 | `merge_branch` | `repo_path: String`, `branch_name: String`, `no_ff: Option<bool> = false` | `OperationResult` | Sidebar 本地分支悬浮合并/右键、远端分支右键 |
| 29 | `delete_branch` | `repo_path: String`, `branch_name: String`, `force: Option<bool> = false` | `String` | Sidebar 悬浮删除/右键，两段式 `-d` → `-D` 弹窗 |
| 30 | `cherry_pick_commit` | `repo_path: String`, `commit_id: String` | `OperationResult` | CommitGraph 右键「遴选此提交」 |
| 31 | `revert_commit` | `repo_path: String`, `commit_id: String` | `OperationResult` | CommitGraph 右键「还原此提交」 |
| 32 | `reset_to_commit` | `repo_path: String`, `commit_id: String`, `mode: ResetMode` | `OperationResult` | CommitGraph 右键 Soft / Mixed / Hard（Hard 需 ConfirmModal） |
| 33 | `get_remotes` | `repo_path: String` | `Vec<String>` | `quickCommitAndPush` 检查是否关联远端 |
| 34 | `git_push` | `repo_path: String`, `remote: Option<String>`, `branch: Option<String>`, `force: Option<bool> = false` | `String` | Header「推送」、`quickCommitAndPush` |
| 35 | `git_pull` | `repo_path: String`, `remote: Option<String>`, `branch: Option<String>` | `String` | Header「拉取」 |
| 36 | `git_fetch` | `repo_path: String`, `remote: Option<String>` | `String` | Header「抓取」 |
| 37 | `list_tags` | `repo_path: String` | `Vec<TagItem>` | `openRepo`、`fetchRepo`、标签变更后刷新 |
| 38 | `create_tag` | `repo_path: String`, `name: String`, `target_sha: Option<String>`, `message: Option<String>` | `TagItem` | Sidebar 新建标签表单、CommitGraph 右键弹窗 |
| 39 | `delete_tag` | `repo_path: String`, `name: String` | `String` | Sidebar 标签悬浮/右键（ConfirmModal 确认后） |
| 40 | `stash_save` | `repo_path: String`, `message: Option<String>`, `include_untracked: Option<bool> = true` | `String` | Sidebar 新建储藏表单 |
| 41 | `stash_pop` | `repo_path: String`, `index: Option<usize>` | `String` | Sidebar 储藏悬浮/右键「弹出储藏」 |
| 42 | `stash_apply` | `repo_path: String`, `index: usize` | `String` | Sidebar 储藏悬浮/右键「应用储藏」 |
| 43 | `stash_drop` | `repo_path: String`, `index: usize` | `String` | Sidebar 储藏悬浮/右键「丢弃」（ConfirmModal 确认后） |
| 44 | `stash_list` | `repo_path: String` | `Vec<String>` | `loadStashes` 失败兜底接口（GPUI 可直接用 `stash_list_detailed`） |
| 45 | `stash_list_detailed` | `repo_path: String` | `Vec<StashEntry>` | `openRepo`、储藏变更后刷新 |
| 46 | `stash_show_files` | `repo_path: String`, `index: usize` | `Vec<CommitChangedFile>` | Sidebar 首次展开某条储藏查看文件列表 |

> 系统能力替换：原 `pickDirectory`（`@tauri-apps/plugin-dialog`）迁移为 GPUI `cx.prompt_for_paths(...)`；原 `navigator.clipboard.writeText` 迁移为 GPUI `cx.write_to_clipboard(...)`；原 `listen('git://repo-changed')` 迁移为 `WatcherState` 无框架回调 + channel 投递到 UI 线程。

---

## 7. GPUI 迁移差异与并查清单

为了防止并行开发 worker 产生歧义，以下为现有前端中已确认的**事实核对项**：

1. **无独立远端管理 CRUD**：现前端仅展示远端分支树 + Fetch/Pull/Push + 检出/合并远端分支，无添加/编辑/删除 remote URL 的弹窗或后端命令。
2. **StatusPanel 为 3 组而非 4 组**：现前端将 `unstaged` 与 `untracked` 合并进 `更改` 分组（按角标 `M`/`D`/`U` 区分），冲突单独置顶为 `合并冲突` 分组。
3. **CommitBox 为单输入框**：自适应 `textarea`（60~156px），非独立「标题」「正文」双输入框；首行 50/72 字符计数器实时校验。
4. **ConflictPanel 内嵌在 DiffViewer**：没有独立 `ConflictPanel.tsx`，冲突状态由 `DiffViewer` 自动切换至 `ConflictResolverPanel`。
5. **CommitDetailDrawer 已废弃包装**：实际界面为底部水平分栏 `CommitDetailPanel`。
6. **CommitGraph 无 file_path 过滤 UI**：仅后端 `get_commit_history` 支持 `file_path`，现前端未暴露输入框。
7. **Notice 提示位置**：现前端无独立 floating Toast，仅渲染在 `CommitBox` 内；GPUI 迁移建议增加轻量全局右下角 Toast（3s 自动消失），保证 `history` 视图复制 SHA 等操作也有可见反馈。
8. **Rust 并行模块建议拆分**：
   - `theme.rs` + `persistence.rs`（双主题令牌与 JSON UI 状态持久化）
   - `utils/{file_tree, inline_diff, syntax_highlight}.rs`（纯算法与单元测试，零 UI 依赖）
   - `state.rs`（全局 `AppState`、6 个竞态序号、异步调度、watcher 防抖与聚焦刷新）
   - `components/{confirm_modal, context_menu, error_alert, file_tree_view, toast}.rs`
   - `views/{welcome, header, status_bar, sidebar, status_panel, commit_box, diff_viewer, split_diff_view, conflict_resolver, commit_graph, graph_canvas, commit_detail_panel}.rs`
