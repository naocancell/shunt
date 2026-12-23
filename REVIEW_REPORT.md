# my-git 项目审查报告

> 审查日期：2026-09-05
> 审查范围：`src-tauri/`（Rust 后端 + Tauri 命令层）、`src/`（React 19 前端 + 状态层）、`tests/` 与 `src-tauri/tests/`（测试）、构建与打包配置
> 代码规模：后端约 2.4k 行 Rust（14 个 git 引擎/命令文件）、前端约 3.6k 行 TS/TSX（11 个模块）、测试约 1.7k 行

---

## 一、结论速览

| 等级 | 数量 | 代表问题 |
|---|---|---|
| **P0 严重（安全/数据丢失/构建损坏）** | 4 | `discard_changes` 绝对路径可删仓库外文件；删除分支恒为 `-D`；`tests/` 测试套件编译不通过；Push/Pull 无超时可能永久挂起 |
| **P1 功能缺陷** | 9 | 提交历史只加载 100 条且不分页；merge commit 详情不完整；annotated tag 徽章丢失；无文件监听自动刷新；冲突无法解决 |
| **P2 性能与工程** | 8 | 历史查询每页全量 revwalk；`get_commit_details` O(n²) 解析 patch；store 全量订阅；命令层重复 `Repository::open` |
| **P3 体验与新增能力** | 12+ | 行级暂存、冲突解决、blame、revert/cherry-pick、Tag 管理、远端凭据配置等 |

**总体判断**：架构分层清晰（git 引擎 / 命令层 / API 桥接 / store 四层解耦良好），错误处理与 DTO 契约做得比较扎实，**`src-tauri/tests/` 的 36 个用例实测全部通过**（含 585 行对抗性测试，质量很高）。但存在 **1 个可导致仓库外文件被删除的路径校验漏洞**、**1 个失效且无人构建的测试套件**（根因：独立 workspace + 零 CI），以及**若干"看起来已完成、实际未接通"的功能**（分页、tag、stash 初始化、冲突处理）。

---

## 二、P0 严重问题

### P0-1 `discard_changes` 路径校验可被绝对路径绕过 —— 可删除仓库外任意文件

**位置**：`src-tauri/src/git/staging_engine.rs:246-296`

```rust
let rel_path = Path::new(&clean_str);
if rel_path.components().any(|c| c == std::path::Component::ParentDir) {
    return Err(...);        // 只检查了 ..
}
let full_path = workdir.join(rel_path);   // ← 绝对路径会整体替换
...
} else if full_path.exists() {
    fs::remove_file(&full_path)?;         // ← 删到仓库外
}
```

**原理**：Rust 的 `Path::join` 语义是"若参数路径为绝对/带根，则整体替换"。传入 `C:/Users/xxx/Desktop/a.docx` 时，`components()` 的结果是 `[Prefix, RootDir, Normal]`——**不含 `ParentDir`**，因此校验通过；随后 `workdir.join()` 直接返回该绝对路径，`index.get_path()` 查不到（index 内是相对路径），最终走到 `fs::remove_file` / `remove_dir_all` 分支，删除仓库外文件。

**影响**：Tauri IPC 是本地可信边界，但这是**纵深防御缺失**——任何一次前端传参异常（或未来接入外部输入）都会造成不可逆的磁盘删除。同一文件里 `stage_files`（L32-53）则完全没有任何路径校验。

**修复**（建议抽成统一工具函数，所有接收路径的命令都调用）：

```rust
fn is_safe_rel_path(p: &Path) -> bool {
    p.is_relative()
        && !p.components().any(|c| matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ))
        && !p.to_string_lossy().contains('\0')
}
```

### P0-2 删除分支确认弹窗形同虚设 —— 恒为强制删除

**位置**：`src/components/Sidebar/Sidebar.tsx:99-104`

```rust
// Sidebar.tsx
const handleConfirmDeleteBranch = () => {
    deleteBranch(deleteModalState.branchName, true);   // ← 硬编码 force = true
};
```

弹窗文案写的是"如果该分支包含未合并的提交，删除后**可能会**丢失这些提交"，暗示有安全回退，但后端收到 `force=true` 后直接执行 `git branch -D`，**未合并分支会被静默删除且无法通过 reflog 之外的手段找回**。

**修复**：改为两段式——先 `-d`；后端返回失败且 stderr 含 "not fully merged" 时，弹出"该分支有 N 个未合并提交，是否强制删除？"的二次确认，再发 `-D`。同时把未合并提交数回传给前端展示。

### P0-3 `tests/` 独立测试套件无法编译（README 宣称的"14 阶段全绿"不成立）

**位置**：`tests/test_tier1_features.rs`、`tests/test_tier2_boundaries.rs`、`tests/e2e_git_lifecycle.rs`

三个文件对 Tauri 命令层函数的调用**均比实际签名多一个参数**：

```rust
// 实际签名：open_repository(repo_path: String)  —— 1 个参数
let info = open_repository(Some(fix.path_str.clone()), None).await.unwrap();  // 2 个
let diff = get_file_diff(Some(path), None, Some("code.py".to_string()), false); // 4 个 vs 3 个
let c = commit(Some(path), None, "init".to_string(), None, None);               // 5 个 vs 4 个
```

**证据链**：

1. `tauri-macros 2.6.3` 的 `src/command/wrapper.rs` 在展开时 `#function` 原样输出，**命令函数签名不会被改写、也不会注入额外参数**；
2. 同一批命令函数在 `src-tauri/tests/test_adversarial.rs` 中是用**原始参数个数**调用的（如 `cmd_open_repository(String::new())`），该套件可正常编译；
3. `tests/target/debug/deps/` 下 `libtier1_features-*.rmeta`、`libtier2_boundaries-*.rmeta` 均为 **0 字节**（cargo 编译失败时留下的空占位）。

**影响**：`cargo run --bin e2e_git_lifecycle` 与 `cargo test --manifest-path tests/Cargo.toml` 均不可用；README 中"32 项测试""端到端 14 阶段全绿"的可信度受损。**真正有效的后端测试都在 `src-tauri/tests/`（7 个文件、含 585 行对抗性测试），README 的目录结构说明里完全没有提到它。**

**为什么它能悄悄烂掉（根因）**：

```toml
# 根 Cargo.toml
[workspace]
members = ["src-tauri"]        # ← 只有 src-tauri，tests/ 不在其中

# tests/Cargo.toml
[workspace]                     # ← 自己声明为独立 workspace
```

也就是说根目录执行 `cargo test` **根本不会构建 `tests/`**——它必须靠 `cargo test --manifest-path tests/Cargo.toml` 单独触发。而项目下**没有任何 CI 配置**（`.github/workflows/` 不存在）。「不在默认构建路径上 + 无 CI」= 编译错误可以无限期潜伏，这正是本问题的成因。

**修复**：删除 `Some(...)/None` 包装、改为直接传值；或统一改为调用 `git::` 引擎层函数（与 `src-tauri/tests/` 风格一致）。**更关键的是补 CI**：至少加一条 `cargo test --manifest-path tests/Cargo.toml`（或把 `tests/` 并入根 workspace），否则修完还会再烂。

### P0-4 Push / Pull / Fetch 走 Git CLI，无超时、无凭据策略

**位置**：`src-tauri/src/git/cli_fallback.rs:27-55`、`remote_and_branch.rs:76-148`

```rust
let output = cmd.output()   // ← 无超时，会一直阻塞
```

- Windows 下 `CREATE_NO_WINDOW` 已处理黑框，但未设置 `GIT_TERMINAL_PROMPT=0` / `GIT_ASKPASS`，在宿主装了 credential helper 且交互的场景可能挂起等待输入；
- 网络异常或远端无响应时，`spawn_blocking` 线程永久阻塞 → 前端 `syncLoading` 永不复位，Pull/Push/Fetch 按钮永久禁用。

**修复**：

```rust
cmd.env("GIT_TERMINAL_PROMPT", "0")
   .env("GCM_INTERACTIVE", "never")
   .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
// 用 wait_timeout（如 wait-timeout crate）或 tokio::time::timeout 包一层，超时 kill 并返回明确错误码
```

前端侧也应加乐观超时/取消按钮。

---

## 三、P1 功能缺陷

| # | 问题 | 位置 | 说明 |
|---|---|---|---|
| P1-1 | **提交历史只加载前 100 条，且从不分页** | `useGitStore.loadCommits` 恒为 `(100, 0)`；`CommitGraph.tsx` 无触底加载 | `CommitHistoryPage.has_more` 字段已定义但**全项目零引用**。R3 需求"数千至上万 commit 流畅浏览"实际未达成——万级仓库只能看到最近 100 条。修复：CommitGraph 监听 `virtualItems` 末项索引，接近末尾时追加 `loadCommits(200, commits.length)`，并把结果 `concat` 而非替换。 |
| P1-2 | **Merge commit 详情只 diff 第一父** | `graph_builder.rs:297` `commit.parents().next()` | 三方/octopus 合并提交的变更文件列表只反映第一父的差异，遗漏其他分支的改动。应对所有父做 `--cc` 式合并差异，或至少在 UI 标注"仅显示相对第一父的改动"。 |
| P1-3 | **Annotated tag 徽章丢失** | `graph_builder.rs:54` `r_res.target()` | 附注标签（`git tag -a`）的 `target()` 返回的是 **tag object 的 OID**，不是 commit OID，导致 ref 映射键错位，图谱上不会显示任何附注标签。修复：改为 `r_res.peel_to_commit().ok().map(|c| c.id())`，并优先于 `target()`。 |
| P1-4 | **无任何自动刷新机制** | 全局 | 没有 `notify` 文件监听，也没有轮询。IDE 里保存文件、命令行执行 git 操作后，UI 完全不更新，必须手动点刷新。这是 Git GUI 的核心体验缺失。建议：Rust 侧用 `notify` 监听 `.git` + 工作区，变更时通过 Tauri event 推前端（或退化为 5s 轮询 `get_status`）。 |
| P1-5 | **冲突状态只能看、不能解** | `status_tracker.rs:44`、`types.rs:has_conflicts` | 后端能识别 `CONFLICTED`，但既没有 `ours/theirs/merge` 三种版本内容的读取接口，也没有"标记已解决"接口；前端 `has_conflicts` **零引用**。仓库一旦进入冲突态，用户在本工具内无路可走。 |
| P1-6 | **切换分支会重置手动设置的提交署名** | `useGitStore.checkoutBranch` → `openRepo` | `openRepo` 每次都会用 `getSignature` 覆盖 `authorName/authorEmail`，用户在 CommitBox 里临时填的身份会在 checkout/pull 后丢失。修复：仅在用户未手动修改过时同步（加 `identityTouched` 标志）。 |
| P1-7 | **DiffViewer 的 Hunk 折叠状态跨文件残留** | `DiffViewer.tsx:29` `collapsedHunks` | 折叠状态按 hunk 索引记录，切换文件后不重置 → 新文件沿用上一个文件的折叠位置。修复：`useEffect(() => setCollapsedHunks({}), [selectedFile?.path])`。 |
| P1-8 | **提交后 `repoInfo.head_commit_sha` 不更新** | `useGitStore.createCommit` | 只调 `refreshStatus` + `loadCommits`，底部状态栏的 `HEAD xxxxxxx` 会一直停留在旧 SHA，直到下次 `openRepo`。 |
| P1-9 | **打开仓库后 Stash 数量永远显示"空"** | `useGitStore.openRepo` | `loadStashes()` 只在 stashSave / stashPop 之后调用，Header 下拉里的 `${stashes.length}个` 在切换仓库后不刷新。应在 `openRepo` 末尾调用一次。 |

**其他已确认的小缺陷：**

- **硬编码默认路径** `c:/CodeProject/RustProject/my-git` 出现在 `useGitStore.ts:141`、`api/git.ts:30`、前端测试三处。非开发机上首次启动必然打开失败（表现为一条 `INVALID_GIT_REPO` 报错）。应改为"无历史记录则显示空态引导页"。
- **Sidebar 路径输入框初值不同步**：`useState(repoPath)` 只在挂载时取一次，切换仓库后不更新；提交后还被清空为 `''`。
- **Stash 下拉菜单点击外部不关闭**（只有 `onMouseLeave`）。
- **`removeRepository` 删空列表后状态不一致**：删到最后一个时 `repoPath` 仍指向已移除的仓库，UI 与列表脱节。
- **React 19 StrictMode 下 `openRepo` 双调用**：`main.tsx` 启用了 StrictMode，开发环境 mount effect 执行两次 → 启动时两套全量 IPC 并发。应加 `didInit` ref 或请求去重。

---

## 四、P2 性能与工程优化

| # | 问题 | 位置 | 建议 |
|---|---|---|---|
| P2-1 | 每页历史都全量 revwalk + `find_commit` 全部 OID | `graph_builder.rs:96-116` | `all_oids` 每次请求都从头遍历整个仓库，且为计算车道必须遍历 `offset` 之前的所有提交。建议按 `(head_sha, refs 指纹)` 缓存 OID 序列与车道快照，分页时只做切片。 |
| P2-2 | `get_commit_details` 对每个 delta 重新解析整份 diff | `graph_builder.rs:338` | `Patch::from_diff(&diff, i)` 在循环里被调用 N 次，每次都重新解析全量 patch → **O(n²)**。上千文件的提交会明显卡顿。改为一次 `Patch::from_diff` 遍历所有 hunk，或直接用 `diff.stats()` + 逐个 `Delta` 的 `flags` 推断。 |
| P2-3 | 每个 Tauri 命令都重新 `Repository::open` | 所有 `git/*.rs` | 打开仓库会重读 config、索引、packfile 缓存。高频操作（status/diff）可引入按路径的 repo 缓存（注意 `Repository` 非 `Sync`，需 `Mutex` 或线程局部存储）。 |
| P2-4 | `check_is_binary` 最多读 3 次文件/3 次 blob | `diff_generator.rs:7-52` | 先判 `DiffFlags::BINARY` 短路；blob 内容读取可加 LRU 缓存。 |
| P2-5 | 前端 `useGitStore()` 全量订阅 | `App.tsx:18` 及多个组件 | 未传 selector，任何状态变化（含 `diffLoading` 每次翻转）都会重渲染整棵组件树。改为按字段 selector 或使用 `useShallow`。 |
| P2-6 | 前端错误码逃逸类型检查 | `useGitStore.ts` | `'PUSH_FAILED' / 'CHECKOUT_FAILED' / 'STASH_FAILED'` 等不在 `GitErrorCode` 联合类型中；因为 `err?.code` 是 `any`，`any \|\| 'PUSH_FAILED'` 结果仍是 `any`，TS 检查被绕过。应把 `callIpc` 的 catch 收敛为 `(err as GitError)`，并扩充前端错误码枚举。 |
| P2-7 | `core.quotepath=false` 已处理中文路径，但 diff 未限制大小 | `diff_generator.rs` | 超大文件（>10MB）或超大 diff 会一次性序列化到前端，无行数/字节数上限，可能卡死 webview。建议加 `MAX_DIFF_BYTES` 截断并提示"文件过大，仅显示前 N 行"。 |
| P2-8 | CSP 关闭、权限过宽 | `tauri.conf.json` `security.csp: null`；`capabilities/default.json` `core:default` | 本地应用风险有限，但建议配置最小 CSP，并用细粒度权限替换 `core:default`（Tauri 2 支持 `core:app:default` 等细分）。 |

---

## 五、建议新增的能力（按投入产出排序）

### 第一梯队：补齐"看起来有、实际没有"的缺口

1. **提交历史无限滚动 + 全量搜索**：`has_more` 接通；搜索从"仅当前 100 条"升级为后端过滤（`revwalk` + message/author 匹配），支持 SHA 直接定位。
2. **文件监听自动刷新**（P1-4），这是从"能用"到"好用"的分水岭。
3. **冲突解决面板**：读取 `ours/theirs/merge` 三版本内容 + "标记已解决"，并把 `has_conflicts` 用起来（顶部显著警示、禁止提交）。

### 第二梯队：日常高频 Git 操作

4. **行级/块级暂存**（stage hunk / stage selection）—— DiffViewer 已有 hunk 结构，加按钮即可。
5. **提交操作集**：`revert`、`cherry-pick`、`reset --soft/--mixed/--hard`（到指定提交）。CommitGraph 右键菜单是天然入口。
6. **分支对比与合并**：分支 A..B 的 diff、merge 操作（当前只能 checkout，无法合并）。
7. **Tag 管理**：创建/删除/推送 tag（顺带修掉 P1-3 的附注标签显示问题）。
8. **Stash 可视化列表**：当前 `stashes` 只显示数量，应列出每条 stash 并可 apply / drop / 查看内容。

### 第三梯队：工程化与个性化

9. **远端凭据配置**：SSH key 路径、HTTPS token、credential helper 选择（配合 P0-4 一并解决）。
10. **Git 配置编辑**：`user.name/email`、`core.autocrlf`、remote 增删改。
11. **单文件历史 / Blame**：文件级 log 与行级 blame。
12. **子模块支持**：当前 `get_status` 对 submodule 变更无感知。
13. **提交模板与规范**：`.gitmessage`、commitlint 校验、GPG 签名开关。
14. **UI/UX**：主题切换（`tailwind.config.js` 已配 `darkMode: 'class'` 但只有暗色）、全局快捷键、最近打开仓库、多标签页。

---

## 六、测试与文档

| 项 | 现状 | 建议 |
|---|---|---|
| `src-tauri/tests/`（7 文件，含 585 行对抗测试） | **质量很好**且**实测全绿**：36/36 通过（`cargo test`，含空仓库、游离 HEAD、二进制、删除、octopus 合并、index.lock、合并冲突、契约对齐） | 保持；补充 annotated tag、路径穿越两个回归用例 |
| `tests/`（tier1/tier2/e2e） | **编译不通过**（P0-3），且**不在根 workspace 内、无 CI**，永远不会自动构建 | 修复或删除；并入根 workspace 或加 CI 步骤；README 同步 |
| CI | **完全没有**（`.github/workflows/` 不存在） | 必须补：至少 `cargo test` + `cargo test --manifest-path tests/Cargo.toml` + `tsc --noEmit` + `vitest run` |
| `src/tests/git.test.ts`（11 用例，vitest 全部通过） | **全部跑在浏览器 mock 分支上**，真实 IPC 契约零覆盖 | 增加对 `callIpc` 的 mock，验证参数名/shape 与 Rust 端 snake_case 一致 |
| 契约一致性 | 无自动化校验 | 建议加一个"Rust DTO 序列化 → 与 `src/types/git.ts` 字段逐一比对"的测试（已有 `test_adversarial_contract_branch_list_aligned` 的雏形，可扩展到全部 DTO） |
| README | 目录树未包含 `src-tauri/tests/`；测试数量与实际不符 | 同步更新；把"如何新增一个 Tauri 命令"写进文档 |

---

## 七、建议的修复顺序

1. **立即**：P0-1（路径校验）→ P0-2（删除分支 force）→ P0-4（超时与凭据）
2. **本周**：P0-3（测试套件）+ **补 CI**（否则 P0-3 会复发）→ P1-1（分页）→ P1-3（tag）→ P1-4（自动刷新）
3. **本迭代**：P1-5（冲突解决）→ P1-6/7/8/9（状态一致性小修）→ P2-1/2（性能）
4. **后续**：按第五节的梯队推进新能力

---

## 附：本次审查的验证方式

- 静态通读全部 14 个 Rust 源文件、11 个前端模块、7+3 个测试文件与构建配置
- `npx tsc --noEmit` → 通过（0 error）
- `npx vitest run` → 11/11 通过
- 查阅 `tauri-macros 2.6.3` 宏展开源码确认命令函数签名未被改写
- 分析 `tests/target/debug/deps/` 产物（0 字节 rmeta 判定编译失败）
- **直接比对命令签名与 `tests/` 调用点（决定性证据）**：

  | 命令真实签名（`src-tauri/src/commands/`） | 参数数 | `tests/` 中的调用 | 参数数 |
  |---|---|---|---|
  | `open_repository(repo_path: String)` | 1 | `open_repository(Some(path), None)` | 2 |
  | `get_file_diff(repo_path: String, file_path: String, staged: bool)` | 3 | `get_file_diff(Some(p), None, Some("code.py"), false)` | 4 |
  | `commit(repo_path: String, message: String, author_name: Option<String>, author_email: Option<String>)` | 4 | `commit(Some(p), None, "init".to_string(), None, None)` | 5 |

  Tauri 不会注入或包装参数，多传实参在 Rust 类型系统下必然是 `E0061`（参数数量不匹配）硬错误，与 0 字节 rmeta 产物互相印证。

- **`cargo test`（根 workspace）已跑完，全绿** ✅（耗时 29 分钟）：

  | 套件 | 用例数 | 结果 |
  |---|---|---|
  | `test_adversarial.rs` | 11 | 11 passed |
  | `test_commit.rs` | 7 | 7 passed |
  | `test_diff.rs` | 3 | 3 passed |
  | `test_graph.rs` | 2 | 2 passed |
  | `test_repo.rs` | 5 | 5 passed |
  | `test_staging.rs` | 4 | 4 passed |
  | `test_status.rs` | 4 | 4 passed |
  | doc-tests | 0 | — |
  | **合计** | **36** | **36 passed / 0 failed** |

  注意：根 workspace `members = ["src-tauri"]`，这次运行**只覆盖 `src-tauri/tests/`**，`tests/` 独立 workspace 未被构建——这恰恰再次印证了 P0-3 的根因（不在默认构建路径上 + 无 CI）。P0-3 结论不受影响。
