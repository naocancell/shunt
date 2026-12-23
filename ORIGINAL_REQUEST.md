# Original User Request

## Initial Request — 2026-09-04T01:25:56Z

基于 Tauri 框架与 Rust 构建的高性能本地 Git 图形化桌面管理工具，前端采用 React + TypeScript + Tailwind CSS，底层结合 git2 与 Git CLI 提供毫秒级状态响应与超流畅的提交图谱可视化。

Working directory: c:\CodeProject\RustProject\my-git
Integrity mode: development

## Requirements

### R1. 仓库管理与工作区变动追踪
支持打开并切换任意本地 Git 仓库路径。高效提取工作区（Working Tree）与暂存区（Index）的文件变动状态，将变动清晰区分为 Unstaged、Staged、Untracked，支持单文件与批量选择。

### R2. 差异对比（Diff）与暂存提交工作流
提供直观的代码 Diff 视图，清晰呈现文件级与行级修改增删。支持对文件或修改进行暂存（Stage）、撤销暂存（Unstage）、丢弃工作区更改（Discard）。提供 Commit 编辑面板，支持输入提交说明并完成原子提交。

### R3. 高性能提交历史与分支拓扑图谱
实现高性能的提交历史（Commit History）遍历与分支合并拓扑图（Commit Graph）渲染。在包含数千至上万个 Commit 的中大型仓库中，通过虚拟滚动或分页加载机制确保 60fps 的流畅浏览与即时查看任意提交详情。

### R4. 架构与性能工程
Rust 后端负责底层 Git 核心交互（基于 git2 内存级读取并兼顾外部 Git 工具流），通过 Tauri 命令提供安全的异步 IPC 调用。前端采用现代响应式设计，组件解耦良好，保证无阻塞主线程的流畅交互体验。

### R5. 自动化测试与端到端验证
为核心 Git 操作与 IPC 接口提供完善的 Rust 单元测试和集成测试，通过脚本在临时测试仓库中自动化模拟“初始化 → 修改 → 暂存 → 提交 → 分支合并”全链路，确保操作的正确性与数据一致性。

## Acceptance Criteria

### 编译与工程健全性
- [ ] 后端通过 `cargo check` 与 `cargo test`，无编译错误与测试失败
- [ ] 前端通过类型检查（`tsc --noEmit` 或 `pnpm build`），无严重 Lint 或类型警告
- [ ] Tauri 项目整体构建配置完备，可成功运行开发模式或输出构建产物

### 核心功能与工作流验证
- [ ] 在测试仓库中，准确读取并分类已跟踪修改（Modified）、未跟踪文件（Untracked）及已删除文件（Deleted）
- [ ] Stage / Unstage 单个文件及全部文件的操作成功，并在 UI 与底层 Git 状态中即时同步
- [ ] 执行 Commit 操作后，成功生成符合 Git 规范的新提交，分支指针正确前移，暂存区对应清空
- [ ] 能解析并正确在前端展示文件的 Unified Diff 结构，含行号与增删高亮
- [ ] 分支拓扑图在包含分支分叉与合并的测试仓库中正确排布并绘制父子连线，节点包含 Short SHA、提交信息、作者及时间

### 自动化验证与测试
- [ ] 运行端到端集成测试脚本（在临时目录中初始化带有分支合并的模拟 Git 仓库），验证后端所有 Git 接口返回数据与预期一致

## Follow-up — 2026-09-05T10:21:05Z

Fix all P0 severity issues (path traversal deletion vulnerability, unconfirmed force branch deletion, broken tests test suite & build integration, and unbounded Git CLI process hang) in my-git repository according to REVIEW_REPORT.md.

Working directory: c:/CodeProject/RustProject/my-git
Integrity mode: development

## Context & Source Findings
Reference: `C:/CodeProject/RustProject/my-git/REVIEW_REPORT.md` (Sections II: P0-1, P0-2, P0-3, P0-4).

## Requirements

### R1. Path Traversal & Arbitrary Deletion Protection (P0-1)
Implement a centralized, robust relative-path safety validator in `src-tauri/src/git/` that strictly rejects absolute paths, drive prefixes (e.g. `C:`), parent directory components (`..`), root components, and null bytes. Apply this check to `discard_changes` (`staging_engine.rs`) and `stage_files` before performing any filesystem operations, ensuring `fs::remove_file` / `remove_dir_all` can never operate on files outside the repository working directory. Add regression unit tests asserting that absolute paths are rejected with error.

### R2. Safe Branch Deletion Protocol (P0-2)
Replace the hardcoded `force = true` branch deletion in `Sidebar.tsx` and the backend command layer with a safe two-stage deletion protocol:
1. Attempt safe deletion (`git branch -d`) first.
2. If the branch contains unmerged commits (Git returns "not fully merged"), return a structured error/status to the frontend so it prompts the user with an explicit warning showing unmerged status before allowing a forced `-D` deletion.

### R3. Fix `tests/` Compilation Errors & Integrate into Workspace (P0-3)
Fix argument count and signature mismatches in `tests/test_tier1_features.rs`, `tests/test_tier2_boundaries.rs`, and `tests/e2e_git_lifecycle.rs` to match the actual signatures of the Tauri commands or underlying Git engine functions.
Ensure `tests/` is either integrated into the workspace or verifiable through build commands, preventing independent test rot in future development.

### R4. Git CLI Timeout & Non-Interactive Execution (P0-4)
Wrap external Git CLI invocations (Push, Pull, Fetch in `cli_fallback.rs` and `remote_and_branch.rs`) with a process execution timeout (e.g., via `wait-timeout` crate or Tokio timeout) and non-interactive environment variables (`GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never`, `GIT_SSH_COMMAND=ssh -o BatchMode=yes`). Ensure hanging network or credential requests abort cleanly with actionable error codes instead of permanently locking the background thread and UI.

## Acceptance Criteria

### Security & Safety
- [ ] Passing an absolute path (e.g., `C:/...` or `/...`) to `discard_changes` or `stage_files` returns a path validation error and does not touch or delete the external file.
- [ ] Branch deletion without explicit confirmation uses safe `-d` semantics; unmerged branches fail safe deletion and require secondary user confirmation for `-D`.

### Stability & Automation
- [ ] External Git CLI fallback commands abort with a timeout error if blocked or unresponsive, without hanging the runtime worker thread.
- [ ] Non-interactive environment variables are consistently set across all `std::process::Command` Git executions.

### Test Verification
- [ ] `cargo check --tests --manifest-path tests/Cargo.toml` and `cargo test --manifest-path tests/Cargo.toml` compile without errors and pass all tests.
- [ ] `cargo test` in `src-tauri` runs cleanly with all 36 existing tests plus new regression tests passing.
- [ ] `npx tsc --noEmit` and `npx vitest run` in the frontend complete with 0 errors.

