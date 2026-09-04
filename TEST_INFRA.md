# E2E 测试基础设施规范与测试矩阵 (TEST_INFRA.md)

> **版本**: v1.0.0  
> **所属模块**: E2E Testing Track (Milestone 5)  
> **维护角色**: E2E Test Suite Engineer (`teamwork_preview_test_writer`)  
> **设计哲学**: 双轨验证 (Dual Track Architecture) + 零污染沙箱 (Hermetic Tempfile Fixture) + 确定性断言 (Deterministic Assertions)

---

## 1. 测试架构与设计哲学 (Architecture & Principles)

### 1.1 双轨验证设计 (Dual Track Verification)
本测试体系贯彻“双轨验证 (Dual Track)”原则：
1. **主轨 (Engine Track)**：直接调用基于 `git2` 的 Rust 内存级核心引擎及 Tauri IPC 处理函数，验证内存级操作的极速响应、数据结构精确度及业务逻辑。
2. **基准参考轨 (Oracle Track)**：在测试沙箱中，使用系统原生 `git` CLI 执行对应标准 Git 命令，捕获其真实输出与状态，作为权威基准（Oracle）进行跨轨交叉比对。

```
+-----------------------------------------------------------------------+
|                 E2E Automated Test Harness (tests/)                   |
+-----------------------------------------------------------------------+
                │                                       │
                ▼ (Engine Track)                        ▼ (Oracle Track)
+-------------------------------+       +-------------------------------+
|  Rust Core / Tauri Commands   |       |  System Git CLI Process       |
|  (git2, status, diff, graph)  |       |  (git status, diff, log, etc) |
+-------------------------------+       +-------------------------------+
                │                                       │
                └───────────────────┬───────────────────┘
                                    ▼
                 Cross-Validation & Strict Assertions
```

### 1.2 零副作用沙箱隔离机制 (Hermetic Sandbox)
- **临时目录隔离**：每个测试套件必须使用 `tempfile::tempdir()` 创建受控临时目录，绝对不写入或污染用户实际工作区。
- **独立 Git 配置**：在沙箱内通过局部 `git config` 设置虚拟用户信息（`user.name = "Test Runner"`, `user.email = "test@mygit.internal"`），与宿主机环境的全局 Git 配置完全解耦。
- **自动清理**：通过 RAII 机制，测试结束时 `TempDir` 析构自动清除临时仓库，保障测试可重复执行且无残留。

---

## 2. 四层测试矩阵体系 (4-Tier Test Matrix)

测试套件从基础功能覆盖至真实复杂场景分为 4 个层级：
- **Tier 1: 核心功能覆盖 (Feature Coverage)**：覆盖 F01 ~ F10 各核心特性，每个特性制定 ≥ 5 个独立细粒度测试用例。
- **Tier 2: 极端边界与容错测试 (Boundary & Corner Cases)**：覆盖未跟踪深层路径、工作区与暂存区删除、二进制文件、空提交拦截、Detached HEAD、无 HEAD 时 Unstage 等异常场景。
- **Tier 3: 跨特性多流程组合 (Cross-Feature Combinations)**：验证分支演进、双态暂存提交、批量选择性丢弃、脏工作区切换等组合状态机。
- **Tier 4: 真实多分支生命周期仿真 (Real-World Scenarios)**：完整模拟从项目初始化、多次多分支并行提交、合并分支到提交图谱车道复用渲染的全流程仿真。

---

## 3. Tier 1: 核心功能覆盖矩阵 (Feature Coverage, ≥5 per feature)

### 3.1 F01: 本地仓库打开与验证 (Local Repository Opening & Validation)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F01-01` | 有效仓库打开 | 沙箱内已执行 `git init`，输入合法绝对路径 | `git rev-parse --is-inside-work-tree` | `is_empty == true`, `path` 正确返回，无报错 |
| `TC-T1-F01-02` | 非法路径拦截 | 输入系统中不存在的伪路径（如 `C:/non_existent_path_xyz`） | 操作系统文件系统状态 | 返回 `GitErrorCode::RepoNotFound` 或 `InvalidGitRepo` |
| `TC-T1-F01-03` | 普通非 Git 目录识别 | 临时创建空文件夹，但未执行 `git init` | `git status` 报错 | 返回 `GitErrorCode::InvalidGitRepo`，提示找不到 .git |
| `TC-T1-F01-04` | Windows 路径正反斜杠规范化 | 路径输入混合反斜杠与正斜杠（如 `C:\test/my-repo`） | Rust `std::fs::canonicalize` | 后端正规化为统一风格，正确打开仓库 |
| `TC-T1-F01-05` | 根目录名称提取 | 路径为 `/path/to/my-awesome-project` | 路径末级目录名 | `repo_info.name == "my-awesome-project"` |

### 3.2 F02: 分支枚举与 HEAD 追踪 (Branch Enumeration & HEAD Tracking)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F02-01` | 空仓库默认分支 HEAD 追踪 | 新建仓库，未提交任何文件 | `git symbolic-ref HEAD` | `current_branch == "main"` 或 `"master"`, `head_commit_sha == None`, `is_empty == true` |
| `TC-T1-F02-02` | 初始提交后分支追踪 | 首次提交完成 | `git branch --show-current` 与 `git rev-parse HEAD` | `current_branch` 存在且 `head_commit_sha` 与 HEAD Commit 匹配 |
| `TC-T1-F02-03` | 多本地分支枚举 | 创建 `feature/login` 与 `bugfix/issue-1` 分支 | `git branch --list` | `branches.local` 包含 3 个分支，且当前分支标记 `is_current == true` 仅 1 个 |
| `TC-T1-F02-04` | 远程追踪分支枚举 | 配置伪 remote 并模拟 `refs/remotes/origin/main` | `git branch -r` | `branches.remote` 包含对应远程分支引用 |
| `TC-T1-F02-05` | 分支目标 Commit SHA 对应 | 分支指向不同 Commit | `git rev-parse <branch>` | 每个分支项中的 `target_commit_sha` 精确匹配其最新提交 |

### 3.3 F03: 内存级工作区扫描 (Memory-grade Working Tree Scanning)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F03-01` | 干净工作区扫描 | 提交后未作任何修改调用 `get_status` | `git status --porcelain` 输出为空 | `status.is_clean == true`, `staged/unstaged/untracked` 长度全为 0 |
| `TC-T1-F03-02` | 单文件新增扫描 | 工作区创建 `hello.txt` | `git status --porcelain` 包含 `?? hello.txt` | `status.untracked.len() == 1`, 路径为 `"hello.txt"` |
| `TC-T1-F03-03` | 单文件修改扫描 | 修改已提交的 `README.md` | `git status --porcelain` 包含 ` M README.md` | `status.unstaged.len() == 1`, `status[0].status == Modified` |
| `TC-T1-F03-04` | 单文件工作区物理删除扫描 | 物理删除已提交的 `README.md` | `git status --porcelain` 包含 ` D README.md` | `status.unstaged[0].status == Deleted` |
| `TC-T1-F03-05` | 毫秒级性能扫描 | 仓库包含 50 个分散文件，批量修改 10 个 | 高精度时钟 `Instant::now()` | 扫描时间在 15ms 以内，无卡顿 |

### 3.4 F04: 三态变更分类 (Tri-State Change Classification)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F04-01` | 纯暂存区变动识别 | 新建文件并暂存到 Index | `git status --porcelain` 包含 `A  file.txt` | 文件仅位于 `status.staged`，`unstaged` 与 `untracked` 无该文件 |
| `TC-T1-F04-02` | 纯未暂存变动识别 | 仅修改工作区文件 | `git status --porcelain` 包含 ` M file.txt` | 文件仅位于 `status.unstaged` |
| `TC-T1-F04-03` | 纯未跟踪变动识别 | 工作区直接新建未追踪文件 | `git status --porcelain` 包含 `?? file.txt` | 文件仅位于 `status.untracked` |
| `TC-T1-F04-04` | 双重混合状态隔离 (Dual-State) | 修改 `f.txt` 并 Stage，随后又在工作区继续编辑 | `git status --porcelain` 包含 `MM f.txt` | `f.txt` 同时且独立出现在 `status.staged` 与 `status.unstaged` |
| `TC-T1-F04-05` | 批量三态同时共存 | 集合包含 Staged 文件、Unstaged 文件与 Untracked 文件 | `git status --porcelain` 对应多行 | 三类列表分别承载对应条目，总数精确一致 |

### 3.5 F05: 单文件 Stage 与 Unstage (Single File Stage & Unstage)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F05-01` | 单个未跟踪文件暂存 | 工作区存在 `a.txt`, `b.txt`，调用 `stage_files(["a.txt"])` | `git add a.txt` 后 `git status` | `a.txt` 移入 `staged`，`b.txt` 仍在 `untracked` |
| `TC-T1-F05-02` | 单个已修改文件暂存 | 修改已跟踪的 `src/lib.rs`，调用 `stage_files` | `git add src/lib.rs` | `src/lib.rs` 从 `unstaged` 转移至 `staged` |
| `TC-T1-F05-03` | 单个已暂存文件取消暂存 | 已暂存 `a.txt`，调用 `unstage_files(["a.txt"])` | `git restore --staged a.txt` | `a.txt` 从 `staged` 移出，工作区文件完整保留 |
| `TC-T1-F05-04` | 针对工作区已删除文件的暂存 | 物理删除文件后暂存该路径 | `git rm <file>` | `staged` 出现 `Deleted` 状态项，Index 正确更新 |
| `TC-T1-F05-05` | 针对已删除暂存项的取消暂存 | 取消暂存的删除操作 | `git restore --staged <file>` | 恢复至工作区删除态（`unstaged` 为 `Deleted`） |

### 3.6 F06: 批量文件操作 (Batch File Operations)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F06-01` | 批量全量暂存 (`stage_all`) | 工作区包含 3 个新文件、2 个修改文件、1 个删除文件 | `git add -A` | `unstaged` 与 `untracked` 全部清空，`staged` 包含全部 6 项 |
| `TC-T1-F06-02` | 批量全量取消暂存 (`unstage_all`) | 全量暂存后调用 `unstage_all` | `git reset` (或 `git restore --staged .`) | `staged` 清空，所有修改与新文件原样退回对应未暂存/未跟踪列表 |
| `TC-T1-F06-03` | 多路径选择性批量暂存 | 传入 3 个特定文件路径列表 | `git add path1 path2 path3` | 仅指定的 3 个文件状态变动，其余文件不受影响 |
| `TC-T1-F06-04` | 多路径选择性批量取消暂存 | 传入 2 个已暂存文件路径 | `git restore --staged path1 path2` | 仅指定的 2 个文件退回未暂存，其余暂存项保持不变 |
| `TC-T1-F06-05` | 批量操作原子性 | 批量列表包含存在文件与正常路径 | Git 事务与 Index 写入一致性 | 整个 Index 一致性保存，状态与磁盘严格对应 |

### 3.7 F07: 丢弃工作区更改 (Discard Working Tree Changes)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F07-01` | 丢弃单个已修改文件更改 | 修改 `config.json`，调用 `discard_changes(["config.json"])` | `git checkout -- config.json` | `config.json` 内容恢复为上次提交内容，`unstaged` 清空 |
| `TC-T1-F07-02` | 丢弃未跟踪文件 | 工作区新建临时文件 `temp.log`，调用 `discard_changes` | 物理删除检查 | `temp.log` 在磁盘上被安全移除，`untracked` 清空 |
| `TC-T1-F07-03` | 丢弃已删除文件变动 (恢复文件) | 物理删除了 `important.rs`，调用 `discard_changes` | `git checkout -- important.rs` | 文件在工作区重新出现且内容完整无损 |
| `TC-T1-F07-04` | 丢弃已暂存后的二次修改 | 针对双态文件丢弃工作区修改 | `git checkout -- <file>` | 工作区恢复为暂存区版本，暂存区内容保持完好 |
| `TC-T1-F07-05` | 跨目录路径注入防护 | 传入 `../../external.txt` 等恶意路径 | 路径安全检查 | 拒绝越界丢弃，返回路径安全错误，保护系统安全 |

### 3.8 F08: 原子提交创建 (Atomic Commit Creation)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F08-01` | 正常原子提交 | 暂存 `file.txt`，输入合法提交说明 `"feat: init project"` | `git commit -m "..."` | 生成新 Commit SHA，HEAD 指针指向该 SHA，`staged` 清空 |
| `TC-T1-F08-02` | 提交元数据校验 (作者与时间戳) | 指定自定义作者名与邮箱调用提交 | `git log -1 --format="%an <%ae>"` | Commit 详情中的作者名与邮箱与传入参数完全一致 |
| `TC-T1-F08-03` | 分支指针同步前移 | 提交后查询当前分支 | `git rev-parse HEAD` 与 `git rev-parse refs/heads/<current>` | 当前分支 ref 指向的新 Commit SHA 严格等于提交返回值 |
| `TC-T1-F08-04` | 多行提交说明支持 | 提交说明包含标题、空行及多行详细说明 | `git log -1 --format="%B"` | Commit 对象保留完整多行格式与换行符 |
| `TC-T1-F08-05` | 连续多次提交演进 | 连续执行 3 次不同文件的修改-暂存-提交循环 | `git rev-list --count HEAD` | 提交计数递增为 3，且后一提交的 `parent_shas` 包含前一提交 |

### 3.9 F09: Unified Diff 生成引擎 (Unified Diff Generation Engine)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F09-01` | 未暂存文件工作区行级差异 | 修改某文件中间 2 行并新增 1 行 | `git diff <file>` | `FileDiff` 包含对应 Hunk，正确生成 Addition 与 Deletion 行 |
| `TC-T1-F09-02` | 已暂存文件与 HEAD 差异 | 暂存文件变动后请求 `staged: true` 的 Diff | `git diff --cached <file>` | 输出暂存区相对于 HEAD 的差异，不包含后续工作区未暂存修改 |
| `TC-T1-F09-03` | 全新文件全量新增 Diff | 对未跟踪或新加入暂存区的文件请求 Diff | `git diff /dev/null <file>` | 所有行均为 `Addition`，`old_lineno` 均为 `None`，`new_lineno` 从 1 递增 |
| `TC-T1-F09-04` | 文件删除全量删除 Diff | 对删除文件请求 Diff | `git diff <file>` | 所有行均为 `Deletion`，`new_lineno` 均为 `None` |
| `TC-T1-F09-05` | Hunk Header 规范格式校验 | 多处分散修改触发多个 Hunk | `git diff` hunk 标头 | `hunk.header` 符合 `@@ -o,l +n,l @@` 规范，增减统计一致 |

### 3.10 F10: 确定性提交图谱与车道分配 (Deterministic Commit Graph & Lane Routing)

| 用例 ID | 测试名称 | 前置条件与输入 | 权威验证源 (Oracle) | 预期输出与关键断言 |
|---|---|---|---|---|
| `TC-T1-F10-01` | 纯线性提交单一车道 | 连续线性提交 4 次 | 拓扑图线性序列 | 所有提交节点的 `lane == 0`，连接直接指向主父节点 |
| `TC-T1-F10-02` | 分支分叉车道展开 | 从 Commit 1 切出分支并提交，Commit 2 也在主干提交 | `git log --graph` 结构 | 分叉节点延伸至 `lane: 1`，两分支拥有不同独立车道 |
| `TC-T1-F10-03` | 分支合并双亲连接 (Merge Commit) | 合并分支生成 Merge 节点 | `git rev-list --parents -1 <merge_sha>` | Merge 节点的 `parent_shas.len() == 2`，包含指向两分支的连接向量 |
| `TC-T1-F10-04` | 车道紧凑回收复用 (Lane Compaction) | 较早分支合并完结后，再开启新分支 | 活跃车道分配算法 | 释放的车道槽位被优先复用，最大活跃车道数不无限膨胀 |
| `TC-T1-F10-05` | 提交引用徽章装配 (Refs Attachment) | 分支头、HEAD 及 Tag 位于特定提交 | `git log --decorate` | 对应 Commit 节点的 `refs` 数组正确包含 Branch/HEAD 标记 |

---

## 4. Tier 2: 极端边界与容错测试矩阵 (Boundary & Corner Cases)

### 4.1 Untracked 场景极端工况
- **TC-T2-UNT-01 (0 字节空文件)**：在工作区创建空文件 `empty.txt`（大小为 0）。状态扫描必须正确识别为 `Untracked`；Diff 请求返回空 Hunk 列表，绝不发生越界或除以零 panic。
- **TC-T2-UNT-02 (深度嵌套子目录)**：在 `deep/nested/sub/dir/level5/test.txt` 创建文件。扫描路径规范化为带有正斜杠的相对路径，Stage 操作能正确保留完整目录层级。
- **TC-T2-UNT-03 (包含中文字符与空格路径)**：文件名命名为 `文档 资料 (2026).txt`。在关闭或开启 Git 路径引号转义时均能正确以 UTF-8 还原，前端展示绝无八进制乱码（如 `\346\226\207`）。
- **TC-T2-UNT-04 (特殊符号路径)**：包含 `#`, `@`, `-`, `_` 等符号的文件路径读写与暂存，保证命令管道无转义注入风险。

### 4.2 Deleted 场景极端工况
- **TC-T2-DEL-01 (工作区删除 vs 暂存区删除)**：在工作区直接删除已提交文件，进入 `unstaged: Deleted`；暂存该删除后进入 `staged: Deleted`，两者互斥且状态清晰。
- **TC-T2-DEL-02 (删除后重新创建同名文件)**：物理删除 `a.txt`，未暂存前又在原地新建内容不同的 `a.txt`。状态扫描应由 `Deleted` 自动重新识别为 `Modified`。
- **TC-T2-DEL-03 (已暂存删除后再取消暂存)**：执行 `unstage_files` 撤销删除的暂存操作，索引应恢复原 Commit 树状态。

### 4.3 Binary 场景极端工况
- **TC-T2-BIN-01 (PNG 二进制文件变动)**：工作区新增一段带有 PNG 文件头（`\x89PNG\r\n\x1a\n`）的二进制图片。Diff 引擎必须捕获到其二进制属性，置 `FileDiff.is_binary == true`，并且 `hunks` 为空数组。
- **TC-T2-BIN-02 (包含 NULL 字节的文本伪装文件)**：文件带有大量可打印文本但包含 `\0` 字节。Diff 引擎防御性将其识别为二进制，防止字符串转换或 JSON 序列化崩溃。

### 4.4 Empty Commit 场景极端工况
- **TC-T2-EMP-01 (暂存区为空提交拦截)**：在 `staged` 没有任何条目时发起 `commit("test")`，系统必须直接拦截并返回 `GitErrorCode::EmptyIndex`，禁止生成空树提交。
- **TC-T2-EMP-02 (空提交说明拦截)**：暂存区有变动但 `message == ""`，返回 `GitErrorCode::EmptyCommitMessage`。
- **TC-T2-EMP-03 (全空白符提交说明拦截)**：`message == "   \n\t  "`，经 trim 校验后判定为空，同样返回 `GitErrorCode::EmptyCommitMessage`。
- **TC-T2-EMP-04 (树未发生变化提交)**：暂存区树 OID 与当前 HEAD 树 OID 相同，防御性拦截，返回 `GitErrorCode::EmptyIndex`。

### 4.5 Detached HEAD 场景极端工况
- **TC-T2-DTH-01 (游离 HEAD 状态识别)**：通过 `git checkout <commit_sha>` 检出具体 Commit。调用 `open_repository` 或 `get_status`，返回的 `RepositoryInfo.is_detached == true`，且 `current_branch == None`。
- **TC-T2-DTH-02 (在 Detached HEAD 上提交)**：在游离状态下暂存并提交，HEAD 正确前移并指向新 Commit，提交图谱保留父子链条。
- **TC-T2-DTH-03 (从 Detached HEAD 安全切回分支)**：检出具体分支名恢复正常分支追踪，`is_detached` 恢复为 `false`。

### 4.6 Initial Commit (No HEAD) 极端工况
- **TC-T2-INI-01 (无任何 Commit 时取消暂存)**：在初次提交前（无 HEAD 存在），用户暂存了 `file.txt` 后又点击 Unstage。不能执行依赖 HEAD 的重置，而应从 Index 直接移除条目，文件安全退回 `Untracked`，系统零崩溃。
- **TC-T2-INI-02 (无 HEAD 时的 Diff 计算)**：初次提交前请求暂存区的 Diff，基准树设为空，正确输出全量 Addition 差异。

### 4.7 锁定与异常场景工况
- **TC-T2-LCK-01 (Index 被锁定检测)**：在 `.git/` 目录下故意创建空的 `index.lock` 文件模拟外部进程占用。调用 `stage_files` 必须捕获锁定错误，返回结构化 `GitErrorCode::IndexLocked`，绝不 panic。

---

## 5. Tier 3: 跨特性多流程组合矩阵 (Cross-Feature Combinations)

### 5.1 组合 1：Branching + Staging + Committing + Merging (全生命周期链)
- **时序流程**：
  1. `git init` -> 创建 `file1.txt` -> `stage_files` -> `commit("C1")`（主干起步）。
  2. 创建并检出新分支 `feature`。
  3. 在 `feature` 分支修改 `file1.txt` -> 暂存 -> `commit("C2: feat")`。
  4. 切回 `main` 分支 -> 新建 `file2.txt` -> 暂存 -> `commit("C3: main progress")`（制造分叉）。
  5. 合并 `feature` 分支入 `main` -> 暂存合并结果 -> `commit("Merge feature into main")`。
- **验证断言**：
  - 最终 HEAD 提交拥有 2 个 Parent SHA（C3 与 C2）。
  - 图谱遍历能同时查看到主干与分支的所有提交。
  - 工作区最终保持清洁（`is_clean == true`）。

### 5.2 组合 2：双态暂存与部分提交 (Dual-State Staging & Selective Commit)
- **时序流程**：
  1. 提交 `code.rs`（内容 5 行）。
  2. 修改 `code.rs` 增加第 6 行并 Stage（此时暂存区已含第 6 行）。
  3. 在工作区继续修改 `code.rs` 增加第 7 行（制造双态）。
  4. 验证 `get_status` 返回 `code.rs` 同时位于 `staged` 与 `unstaged`。
  5. 执行 `commit("add line 6")`。
- **验证断言**：
  - 提交成功，提交对象仅包含第 6 行。
  - 提交完成后，第 7 行仍然完好保留在工作区的 `unstaged` 列表中。
  - 暂存区清空，工作区未暂存列表保留该文件。

### 5.3 组合 3：批量混合暂存与选择性丢弃 (Batch Stage with Mixed States + Selective Discard)
- **时序流程**：
  1. 同时制造 1 个修改文件、1 个新未跟踪文件、1 个删除文件。
  2. 调用 `stage_all` 将三者全量暂存。
  3. 针对其中 1 个文件调用 `unstage_files`。
  4. 针对该被撤销暂存的文件调用 `discard_changes`。
- **验证断言**：
  - 未撤销的 2 个文件继续安全留在暂存区中。
  - 被丢弃的文件完全恢复原始干净状态（或未跟踪被删除）。
  - 此时执行 `commit` 仅提交剩余的 2 个已暂存文件。

### 5.4 组合 4：脏工作区切换分支防护 (Dirty Worktree Checkout Safety)
- **时序流程**：
  1. 在 `main` 分支有未暂存修改文件 `dirty.txt`。
  2. 尝试切换到对 `dirty.txt` 有不同修改内容的 `other-branch` 分支。
- **验证断言**：
  - 检出前置预检工作区冲突，阻止破坏性覆盖并返回安全错误提示。
  - 用户工作区内容不受任何破坏。

---

## 6. Tier 4: 真实多分支项目全生命周期仿真 (Real-World Scenarios)

### 6.1 仿真目标与场景构想
在沙箱中模拟一个现代化敏捷团队进行多特性并发开发的项目生命周期（Multi-branch Git Project Lifecycle Simulation）：
- **角色**：2 名模拟开发者分别在 `feature/backend` 与 `feature/frontend` 上迭代，主干 `main` 偶尔打热修复补丁并打标签。
- **演进拓扑图预期**：
  ```
  *   Merge branch 'feature/backend' into main (Lane 0 <- Lane 1)
  |\
  | * Commit B2 on backend (Lane 1)
  | * Commit B1 on backend (Lane 1)
  * | Commit M2 hotfix on main (Lane 0)
  |/
  *   Commit M1 initial skeleton on main (Lane 0)
  ```

### 6.2 仿真步骤编排 (Step-by-step Scripting)
1. **Phase 1: 仓库奠基 (Genesis)**
   - `init` 仓库并注入局部虚拟用户。
   - 创建 `.gitignore`, `README.md`, `src/main.rs`。
   - 验证三者为 `Untracked`。
   - `stage_all` 并执行 `commit("chore: initial commit")`。
   - 验证 HEAD Commit 生成，`is_clean == true`。

2. **Phase 2: 后端特性分支开发 (Feature Branch Iteration)**
   - 基于 `main` 创建并检出 `feature/backend`。
   - 创建 `src/engine.rs`，暂存并提交 `commit("feat: add core engine")`。
   - 修改 `src/engine.rs` 增加状态机，暂存并提交 `commit("feat: implement status machine")`。
   - 验证此时 `feature/backend` 分支领先 `main` 2 个提交。

3. **Phase 3: 主干热修复 (Main Hotfix in Parallel)**
   - 检出回 `main` 分支。
   - 修改 `README.md` 修复项目文档说明。
   - 检验 `README.md` 为 `Unstaged Modified`，`src/engine.rs` 不存在于当前工作区。
   - 暂存并提交 `commit("docs: update README documentation")`。
   - 验证分支分叉成功（两分支各具不同 HEAD）。

4. **Phase 4: 特性合并 (Merge & Multiline Topology)**
   - 在 `main` 分支上合并 `feature/backend`（无冲突合并）。
   - 生成合并提交 `commit("merge: integrate feature/backend into main")`。
   - 验证合并节点具有 2 个 Parent SHA。

5. **Phase 5: 图谱拓扑计算与车道确定性验证 (Graph Inspection & Lane Routing)**
   - 调用 `get_commit_history(limit = 10, offset = 0)` 提取提交节点。
   - 校验总提交数达到 5 个。
   - 校验 Merge 提交具有 2 条连线：一条直指主干父节点，另一条跨车道连接分支父节点。
   - 校验车道分配处于 `[0, 1]` 范围，算法完成紧凑复用。

6. **Phase 6: 差异与行号精准度审计 (Diff & Line Number Audit)**
   - 选取历史中某次提交，调用 `get_commit_details` 校验变更文件列表与增删行数。
   - 针对修改文件调用 `get_file_diff` 验证 Hunk 标头与行号严格单调递增。

---

## 7. 契约模型与数据结构映射表 (Contract Mapping)

所有测试用例的断言均基于以下强类型契约模型（对应 `src-tauri` / `PROJECT.md`）：

```rust
// 状态条目契约
pub struct FileStatusItem {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileDeltaStatus, // Modified, Added, Deleted, Renamed, Untracked, Conflicted
    pub is_staged: bool,
}

// 仓库整体状态
pub struct RepoStatus {
    pub staged: Vec<FileStatusItem>,
    pub unstaged: Vec<FileStatusItem>,
    pub untracked: Vec<FileStatusItem>,
    pub is_clean: bool,
    pub has_conflicts: bool,
}

// 差异比对契约
pub struct FileDiff {
    pub file_path: String,
    pub old_file_path: Option<String>,
    pub is_binary: bool,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<DiffHunk>,
}

// 提交图谱节点
pub struct CommitNode {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub parent_shas: Vec<String>,
    pub lane: usize,
    pub connections: Vec<CommitGraphConnection>,
    pub refs: Vec<GitCommitRef>,
}
```

---

## 8. 自动化测试套件执行指南 (Execution Guide)

### 8.1 目录结构规划
```text
tests/
├── Cargo.toml                 # 测试工程独立清单 (依赖 git2, tempfile, serde 等)
├── e2e_git_lifecycle.rs       # 真实端到端仿真测试主脚本 (可作为 bin 或 test 运行)
└── common/
    └── mod.rs                 # 临时沙箱辅助库 (TestRepoFixture)
```

### 8.2 测试执行命令
- **执行全部测试**：
  ```powershell
  cargo test --manifest-path tests/Cargo.toml
  ```
- **以独立 Harness 脚本形式运行完整生命周期仿真（输出控制台实时彩显与详细阶段追踪）**：
  ```powershell
  cargo run --manifest-path tests/Cargo.toml --bin e2e_git_lifecycle
  ```
- **输出捕获与详情排查**：
  ```powershell
  cargo test --manifest-path tests/Cargo.toml -- --nocapture
  ```
