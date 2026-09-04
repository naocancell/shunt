# my-git: 高性能本地 Git 桌面管理工具

基于 **Tauri 2.0 + Rust + React 19 + TypeScript + Tailwind CSS** 构建的轻量、极速、无卡顿的本地 Git 图形化管理工具。

---

## 核心技术栈

- **桌面运行时**: [Tauri 2.0](https://v2.tauri.app/)（轻量、低内存占用、原生窗口体验）
- **核心引擎**: Rust + [`git2`](https://docs.rs/git2)（libgit2 内存级直接交互）+ Git CLI 异步协同
- **前端框架**: React 19 + TypeScript + Tailwind CSS
- **状态管理**: [Zustand](https://github.com/pmndrs/zustand)
- **图谱渲染**: HTML5 Canvas + [@tanstack/react-virtual](https://tanstack.com/virtual) 虚拟滚动（60fps 流畅浏览万级提交）

---

## 项目架构与目录结构

```text
my-git/
├── src-tauri/                  # Rust 后端 (Tauri 2.0)
│   ├── src/
│   │   ├── commands/           # 12 个 Tauri 异步 IPC 命令接口
│   │   ├── git/                # Git 核心引擎 (状态、差异、暂存、拓扑图谱等)
│   │   ├── lib.rs              # Tauri App 构建器与命令注册
│   │   └── main.rs             # 后端入口
│   ├── capabilities/           # Tauri 权限策略声明 (default.json)
│   ├── Cargo.toml              # Rust 依赖配置
│   └── tauri.conf.json         # Tauri 桌面应用核心配置
├── src/                        # 前端应用 (React 19 + TypeScript)
│   ├── api/                    # Tauri IPC 桥接层与降级模拟驱动
│   ├── components/             # UI 业务组件 (Sidebar, StatusPanel, DiffViewer, CommitGraph, 等)
│   ├── store/                  # 全局状态管理 (useGitStore)
│   ├── types/                  # Git 数据传输对象与强类型定义
│   ├── App.tsx                 # 根页面组件
│   └── main.tsx                # 前端主入口
├── tests/                      # 独立端到端集成测试套件与生命周期测试二进制
├── package.json                # 前端依赖与脚本
├── vite.config.ts              # Vite 6 构建配置
├── tailwind.config.js          # Tailwind CSS 配置
└── .gitignore                  # 生产级 Git 忽略规则
```

---

## 快速开始

### 1. 环境准备

- [Rust](https://www.rust-lang.org/tools/install) (1.78+)
- [Node.js](https://nodejs.org/) (v18+)
- [pnpm](https://pnpm.io/) (推荐) 或 npm / yarn
- 本地已安装 [Git](https://git-scm.com/)

### 2. 安装依赖

```bash
pnpm install
```

### 3. 开发模式启动

运行开发服务器并唤起 Tauri 原生桌面窗口：

```bash
pnpm run tauri dev
```

如果仅需在普通浏览器中快速调试前端界面（内置模拟状态机）：

```bash
pnpm run dev
```

### 4. 生产构建打包

打包前端与 Rust 桌面可执行文件：

```bash
pnpm run tauri build
```

---

## 自动化测试与验证

### 1. 后端单元与集成测试 (32 项测试)

```bash
cd src-tauri
cargo test
```

### 2. 端到端生命周期全链路测试 (14 阶段全绿)

```bash
cargo run --manifest-path tests/Cargo.toml --bin e2e_git_lifecycle
```

### 3. 前端自动化测试

```bash
pnpm test
```
