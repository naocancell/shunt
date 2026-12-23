//! 端到端 Git 全生命周期自动化集成测试与测试套件
//!
//! 覆盖 Tier 1 ~ Tier 4 核心特性矩阵与真实多分支演进场景。
//! 采用双轨验证机制（Rust 核心引擎与 Git CLI 权威参考交叉比对）。

use std::fs;
use std::path::{PathBuf};
use std::process::Command;
use tempfile::TempDir;

use shunt_core::commands::{
    commit, discard_changes, get_branches, get_commit_details, get_commit_history,
    get_file_diff, open_repository, stage_all, stage_files, unstage_all, unstage_files,
    get_status,
};
use shunt_core::git::error::{GitError, GitErrorCode};
use shunt_core::git::types::{
    BranchList, CommitDetail, CommitHistoryPage, CommitNode, DiffLineType, FileDeltaStatus,
    FileDiff, RepoStatus, RepositoryInfo,
};

/// 封装针对 Tauri 异步 IPC 命令的强类型辅助客户端
pub struct TauriApiClient;

impl TauriApiClient {
    pub async fn open_repository(repo_path: &str) -> Result<RepositoryInfo, GitError> {
        open_repository(repo_path.to_string()).await
    }

    pub async fn get_branches(repo_path: &str) -> Result<BranchList, GitError> {
        get_branches(repo_path.to_string()).await
    }

    pub async fn get_status(repo_path: &str) -> Result<RepoStatus, GitError> {
        get_status(repo_path.to_string()).await
    }

    pub async fn stage_files(repo_path: &str, paths: Vec<String>) -> Result<RepoStatus, GitError> {
        stage_files(repo_path.to_string(), paths).await
    }

    pub async fn stage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
        stage_all(repo_path.to_string()).await
    }

    pub async fn unstage_files(repo_path: &str, paths: Vec<String>) -> Result<RepoStatus, GitError> {
        unstage_files(repo_path.to_string(), paths).await
    }

    pub async fn unstage_all(repo_path: &str) -> Result<RepoStatus, GitError> {
        unstage_all(repo_path.to_string()).await
    }

    pub async fn discard_changes(repo_path: &str, paths: Vec<String>) -> Result<RepoStatus, GitError> {
        discard_changes(repo_path.to_string(), paths).await
    }

    pub async fn commit(
        repo_path: &str,
        msg: &str,
        author: Option<&str>,
        email: Option<&str>,
    ) -> Result<CommitNode, GitError> {
        commit(
            repo_path.to_string(),
            msg.to_string(),
            author.map(|s| s.to_string()),
            email.map(|s| s.to_string()),
            None,
        )
        .await?;

        let history = get_commit_history(
            repo_path.to_string(),
            Some(1),
            Some(0),
            None,
            None,
            None,
            None,
        )
        .await?;
        history
            .commits
            .into_iter()
            .next()
            .ok_or_else(|| GitError::new(GitErrorCode::CommitNotFound, "未找到刚创建的提交"))
    }

    pub async fn get_file_diff(repo_path: &str, file: &str, staged: bool) -> Result<FileDiff, GitError> {
        get_file_diff(
            repo_path.to_string(),
            file.to_string(),
            staged,
            None,
            None,
        )
        .await
    }

    pub async fn get_commit_history(
        repo_path: &str,
        limit: usize,
        offset: usize,
    ) -> Result<CommitHistoryPage, GitError> {
        get_commit_history(
            repo_path.to_string(),
            Some(limit),
            Some(offset),
            None,
            None,
            None,
            None,
        )
        .await
    }

    pub async fn get_commit_details(repo_path: &str, sha: &str) -> Result<CommitDetail, GitError> {
        get_commit_details(
            repo_path.to_string(),
            sha.to_string(),
            None,
        )
        .await
    }
}

/// 测试沙箱环境辅助结构体
pub struct TestSandbox {
    pub dir: TempDir,
    pub path: PathBuf,
    pub path_str: String,
}

impl TestSandbox {
    /// 初始化一个隔离的全新 Git 测试仓库
    pub fn new() -> Self {
        let dir = TempDir::new().expect("创建临时测试目录失败");
        let path = dir.path().to_path_buf();
        let path_str = path.to_string_lossy().replace('\\', "/");

        // 使用 Git CLI 初始化仓库
        let init_status = Command::new("git")
            .arg("init")
            .arg(&path)
            .status()
            .expect("执行 git init 失败");
        assert!(init_status.success(), "git init 应该成功");

        // 配置局部虚拟用户名与邮箱，与宿主机全局配置解耦
        Self::run_git_cmd(&path_str, &["config", "user.name", "E2E Test Runner"]);
        Self::run_git_cmd(&path_str, &["config", "user.email", "e2e@shunt.internal"]);
        Self::run_git_cmd(&path_str, &["config", "core.autocrlf", "false"]);
        Self::run_git_cmd(&path_str, &["config", "core.quotepath", "false"]);

        Self {
            dir,
            path,
            path_str,
        }
    }

    /// 在测试沙箱内执行 Git CLI 命令，捕获其标准输出
    pub fn run_git_cmd(repo_path: &str, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(repo_path)
            .output()
            .unwrap_or_else(|e| panic!("执行 git 命令失败 {:?}: {}", args, e));
        
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    /// 在沙箱中创建或修改文件
    pub fn write_file(&self, rel_path: &str, content: &str) {
        let full = self.path.join(rel_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("创建父级目录失败");
        }
        fs::write(full, content).expect("写入文件内容失败");
    }

    /// 在沙箱中写入二进制文件
    pub fn write_binary_file(&self, rel_path: &str, bytes: &[u8]) {
        let full = self.path.join(rel_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("创建父级目录失败");
        }
        fs::write(full, bytes).expect("写入二进制文件失败");
    }

    /// 在沙箱中物理删除文件
    pub fn remove_file(&self, rel_path: &str) {
        let full = self.path.join(rel_path);
        if full.exists() {
            fs::remove_file(full).expect("删除文件失败");
        }
    }
}

/// 执行全生命周期端到端测试主流程
pub async fn run_full_lifecycle_e2e() {
    println!("\n=======================================================");
    println!(">>> 启动 E2E 全流程 Git 生命周期自动化集成测试...");
    println!("=======================================================\n");

    let sandbox = TestSandbox::new();
    let repo_path = sandbox.path_str.clone();

    // =========================================================================
    // Phase 1: 仓库初始化与空仓库探测 (F01, F02, F03)
    // =========================================================================
    println!("[Phase 1] 验证空仓库状态与初始元数据...");
    let repo_info = TauriApiClient::open_repository(&repo_path)
        .await
        .expect("open_repository 应该成功");
    assert!(repo_info.is_empty, "新建仓库 is_empty 必须为 true");
    assert!(!repo_info.is_detached, "初始状态下不应为 detached HEAD");
    assert!(
        repo_info.head_commit_sha.is_none(),
        "空仓库 head_commit_sha 必须为 None"
    );

    let branches = TauriApiClient::get_branches(&repo_path)
        .await
        .expect("get_branches 应该成功");
    assert!(
        branches.local_branches.is_empty(),
        "尚未提交前本地分支列表应为空"
    );

    let status = TauriApiClient::get_status(&repo_path)
        .await
        .expect("get_status 应该成功");
    assert!(status.is_clean, "全新空仓库必须为 clean 状态");
    assert_eq!(status.staged.len(), 0);
    assert_eq!(status.unstaged.len(), 0);
    assert_eq!(status.untracked.len(), 0);
    println!("  -> Phase 1 通过: 空仓库识别准确无误。\n");

    // =========================================================================
    // Phase 2: 文件创建与未跟踪状态捕获 (F03, F04)
    // =========================================================================
    println!("[Phase 2] 创建文件并检测未跟踪（Untracked）状态...");
    sandbox.write_file("README.md", "# Shunt Project\nHigh performance Git GUI.\n");
    sandbox.write_file("src/main.rs", "fn main() {\n    println!(\"Hello\");\n}\n");

    let status = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert!(!status.is_clean, "存在新文件时工作区不应干净");
    assert_eq!(status.staged.len(), 0, "暂存区应仍为空");
    assert_eq!(status.unstaged.len(), 0, "未暂存列表应仍为空");
    assert_eq!(status.untracked.len(), 2, "未跟踪列表应包含 2 个文件");

    let untracked_paths: Vec<String> = status.untracked.iter().map(|i| i.path.clone()).collect();
    assert!(untracked_paths.contains(&"README.md".to_string()));
    assert!(untracked_paths.contains(&"src/main.rs".to_string()));

    // 双轨验证：与原生 git status --porcelain -uall 对比
    let cli_status = TestSandbox::run_git_cmd(&repo_path, &["status", "--porcelain", "-uall"]);
    assert!(cli_status.contains("?? README.md"));
    assert!(cli_status.contains("?? src/main.rs"));
    println!("  -> Phase 2 通过: 未跟踪文件扫描与分类正确，双轨比对一致。\n");

    // =========================================================================
    // Phase 3: 单文件暂存与三态隔离 (F04, F05)
    // =========================================================================
    println!("[Phase 3] 执行单文件暂存并校验三态隔离...");
    let status_after_stage_one = TauriApiClient::stage_files(&repo_path, vec!["README.md".to_string()])
        .await
        .expect("stage_files 应该成功");
    
    assert_eq!(status_after_stage_one.staged.len(), 1, "staged 应有 1 个文件");
    assert_eq!(status_after_stage_one.staged[0].path, "README.md");
    assert_eq!(status_after_stage_one.staged[0].status, FileDeltaStatus::Added);
    assert_eq!(status_after_stage_one.untracked.len(), 1, "src/main.rs 应该仍在 untracked");
    assert_eq!(status_after_stage_one.untracked[0].path, "src/main.rs");
    println!("  -> Phase 3 通过: 单文件 Stage 成功，三态严格隔离。\n");

    // =========================================================================
    // Phase 4: 全量暂存与状态同步 (F06)
    // =========================================================================
    println!("[Phase 4] 执行全量暂存（stage_all）...");
    let status_after_stage_all = TauriApiClient::stage_all(&repo_path)
        .await
        .expect("stage_all 应该成功");
    assert_eq!(status_after_stage_all.staged.len(), 2, "2个文件都应进入暂存区");
    assert_eq!(status_after_stage_all.unstaged.len(), 0);
    assert_eq!(status_after_stage_all.untracked.len(), 0);
    println!("  -> Phase 4 通过: stage_all 批量操作原子性正确。\n");

    // =========================================================================
    // Phase 5: 原子提交生成 (F08)
    // =========================================================================
    println!("[Phase 5] 执行首次原子提交并断言新提交节点...");
    let commit_res = TauriApiClient::commit(
        &repo_path,
        "feat: initial skeleton",
        Some("E2E Author"),
        Some("author@shunt.internal"),
    )
    .await
    .expect("首次提交应该成功");

    assert_eq!(commit_res.summary, "feat: initial skeleton");
    assert_eq!(commit_res.author_name, "E2E Author");
    assert_eq!(commit_res.parent_shas.len(), 0, "Root commit 没有父提交");
    assert_eq!(commit_res.lane, 0, "主干初始车道应为 0");

    let status_after_commit = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert!(status_after_commit.is_clean, "提交完成后工作区应恢复 clean");
    assert_eq!(status_after_commit.staged.len(), 0);

    // 双轨验证：与 git rev-parse HEAD 校验
    let cli_head = TestSandbox::run_git_cmd(&repo_path, &["rev-parse", "HEAD"]).trim().to_string();
    assert_eq!(commit_res.sha, cli_head, "后端返回的 Commit SHA 必须严格等于 CLI HEAD");
    println!("  -> Phase 5 通过: 原子提交成功，分支指针前移，SHA 双轨校验一致。\n");

    // =========================================================================
    // Phase 6: 行级修改与 Unified Diff 审计 (F09)
    // =========================================================================
    println!("[Phase 6] 修改文件并验证 Unified Diff 结构化数据...");
    sandbox.write_file(
        "README.md",
        "# Shunt Project\nHigh performance Git GUI.\n\n## Features\n- Fast Diff\n- Commit Graph\n",
    );

    let status_mod = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert_eq!(status_mod.unstaged.len(), 1);
    assert_eq!(status_mod.unstaged[0].status, FileDeltaStatus::Modified);

    let file_diff = TauriApiClient::get_file_diff(&repo_path, "README.md", false)
        .await
        .expect("get_file_diff 应成功");
    assert!(!file_diff.is_binary, "文本文件 is_binary 必须为 false");
    assert!(file_diff.additions >= 3, "应该包含新增行");
    assert!(!file_diff.hunks.is_empty(), "Hunk 列表不能为空");

    let hunk = &file_diff.hunks[0];
    assert!(hunk.header.starts_with("@@"), "Hunk 标头必须以 @@ 开头");
    let has_additions = hunk.lines.iter().any(|l| l.line_type == DiffLineType::Addition);
    assert!(has_additions, "Hunk 内必须包含 Addition 行");
    println!("  -> Phase 6 通过: Unified Diff 行号与增减块解析准确。\n");

    // =========================================================================
    // Phase 7: 双重状态（Dual-State）捕获与隔离 (F04, Tier 3)
    // =========================================================================
    println!("[Phase 7] 构造并验证双重状态（Dual-State：部分暂存 + 部分工作区修改）...");
    // 暂存现有修改
    TauriApiClient::stage_files(&repo_path, vec!["README.md".to_string()]).await.unwrap();

    // 在工作区继续增加新内容，形成双态
    sandbox.write_file(
        "README.md",
        "# Shunt Project\nHigh performance Git GUI.\n\n## Features\n- Fast Diff\n- Commit Graph\n- Dual State Support\n",
    );

    let dual_status = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert_eq!(dual_status.staged.len(), 1, "README.md 应该存在于 staged");
    assert_eq!(dual_status.unstaged.len(), 1, "README.md 也应该同时存在于 unstaged");

    // 分别验证暂存区 Diff (staged=true) 与工作区 Diff (staged=false)
    let diff_staged = TauriApiClient::get_file_diff(&repo_path, "README.md", true).await.unwrap();
    let diff_unstaged = TauriApiClient::get_file_diff(&repo_path, "README.md", false).await.unwrap();
    assert!(!diff_staged.hunks.is_empty(), "暂存区相对于 HEAD 有 Diff");
    assert!(!diff_unstaged.hunks.is_empty(), "工作区相对于暂存区也有独立 Diff");
    println!("  -> Phase 7 通过: 双重状态文件准确隔离，多维 Diff 解析互不干扰。\n");

    // =========================================================================
    // Phase 8: 丢弃工作区更改与提交暂存变动 (F07, F08)
    // =========================================================================
    println!("[Phase 8] 丢弃未暂存更改，仅提交已暂存部分...");
    TauriApiClient::discard_changes(&repo_path, vec!["README.md".to_string()]).await.unwrap();

    let status_after_discard = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert_eq!(status_after_discard.unstaged.len(), 0, "工作区修改应已被丢弃");
    assert_eq!(status_after_discard.staged.len(), 1, "暂存区内容应完整保留");

    let commit_2 = TauriApiClient::commit(
        &repo_path,
        "docs: update features in README",
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(commit_2.parent_shas.len(), 1, "第二次提交有 1 个父提交");
    assert_eq!(commit_2.parent_shas[0], commit_res.sha);
    println!("  -> Phase 8 通过: discard_changes 安全还原，第二次提交成功。\n");

    // =========================================================================
    // Phase 9: 分支创建、检出与独立演进 (F02, Tier 3 & Tier 4)
    // =========================================================================
    println!("[Phase 9] 创建并检出 feature/calc 分支，进行独立提交演进...");
    TestSandbox::run_git_cmd(&repo_path, &["checkout", "-b", "feature/calc"]);

    let branches_now = TauriApiClient::get_branches(&repo_path).await.unwrap();
    assert_eq!(branches_now.current_branch.as_deref(), Some("feature/calc"));

    sandbox.write_file("src/calc.rs", "pub fn add(a: i32, b: i32) -> i32 { a + b }\n");
    TauriApiClient::stage_all(&repo_path).await.unwrap();
    let commit_feat = TauriApiClient::commit(
        &repo_path,
        "feat: add calculator add function",
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(commit_feat.parent_shas[0], commit_2.sha);
    println!("  -> Phase 9 通过: 特性分支成功提交新功能节点。\n");

    // =========================================================================
    // Phase 10: 主干并行热修复制造分叉 (Branch Forking, Tier 4)
    // =========================================================================
    println!("[Phase 10] 切回主干并创建热修复提交，制造分支拓扑分叉...");
    let main_branch_name = branches_now
        .local_branches
        .iter()
        .find(|b| b.as_str() != "feature/calc")
        .cloned()
        .unwrap_or_else(|| "main".to_string());

    TestSandbox::run_git_cmd(&repo_path, &["checkout", &main_branch_name]);

    sandbox.write_file("HOTFIX.md", "Critical hotfix on main.\n");
    TauriApiClient::stage_all(&repo_path).await.unwrap();
    let commit_hotfix = TauriApiClient::commit(
        &repo_path,
        "fix: main hotfix patch",
        None,
        None,
    )
    .await
    .unwrap();

    assert_eq!(
        commit_hotfix.parent_shas[0], commit_2.sha,
        "热修复与 feature 分支共享同一个祖先提交 commit_2"
    );
    assert_ne!(
        commit_hotfix.sha, commit_feat.sha,
        "分叉两端提交 SHA 绝不相同"
    );
    println!("  -> Phase 10 通过: 分支成功分叉，双端历史独立。\n");

    // =========================================================================
    // Phase 11: 分支合并与双亲拓扑节点生成 (Merge Commit, F10)
    // =========================================================================
    println!("[Phase 11] 在主分支执行无冲突合并，生成带双亲的 Merge Commit...");
    TestSandbox::run_git_cmd(&repo_path, &["merge", "feature/calc", "-m", "merge: integrate feature/calc"]);

    let cli_merge_head = TestSandbox::run_git_cmd(&repo_path, &["rev-parse", "HEAD"]).trim().to_string();
    let merge_parents_str = TestSandbox::run_git_cmd(&repo_path, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    let parent_tokens: Vec<&str> = merge_parents_str.split_whitespace().collect();
    assert!(
        parent_tokens.len() >= 3,
        "Merge commit 必须具有至少 2 个父提交（总 token 数 >= 3）"
    );
    println!("  -> Phase 11 通过: 分支成功合并，双亲节点正常生成。\n");

    // =========================================================================
    // Phase 12: 提交历史图谱拓扑与车道连线审计 (F10)
    // =========================================================================
    println!("[Phase 12] 提取提交历史图谱（get_commit_history）并断言拓扑结构...");
    let history = TauriApiClient::get_commit_history(&repo_path, 20, 0)
        .await
        .expect("get_commit_history 应成功");

    assert!(
        history.total >= 4,
        "总提交数应该不少于 4 个 (实际: {})",
        history.total
    );
    assert_eq!(history.commits[0].sha, cli_merge_head, "首个提交应为 Merge Commit");
    assert_eq!(
        history.commits[0].parent_shas.len(),
        2,
        "Merge 节点的 parent_shas 必须为 2"
    );
    assert!(
        !history.commits[0].connections.is_empty(),
        "Merge 节点必须包含拓扑连线"
    );
    println!("  -> Phase 12 通过: 历史图谱拓扑算法与车道连线验证成功。\n");

    // =========================================================================
    // Phase 13: 提交详情与变更文件清单审计
    // =========================================================================
    println!("[Phase 13] 查询单个提交详情（get_commit_details）...");
    let feat_details = TauriApiClient::get_commit_details(&repo_path, &commit_feat.sha)
        .await
        .expect("get_commit_details 应成功");
    assert_eq!(feat_details.sha, commit_feat.sha);
    assert!(feat_details.changed_files.iter().any(|f| f.path == "src/calc.rs"));
    assert!(feat_details.total_additions > 0);
    println!("  -> Phase 13 通过: 提交详情与变更文件统计完全一致。\n");

    // =========================================================================
    // Phase 14: 极端边界与容错测试 (Tier 2 Boundary Cases)
    // =========================================================================
    println!("[Phase 14] 运行 Tier 2 极端边界与容错测试...");

    // Case 1: 暂存区为空时提交拦截
    let empty_commit_err = TauriApiClient::commit(&repo_path, "empty commit attempt", None, None).await;
    assert!(empty_commit_err.is_err(), "空暂存区提交必须报错");
    assert_eq!(
        empty_commit_err.unwrap_err().code,
        GitErrorCode::EmptyIndex,
        "必须返回 EmptyIndex 错误码"
    );

    // Case 2: 空提交信息拦截
    sandbox.write_file("dummy.txt", "dummy\n");
    TauriApiClient::stage_files(&repo_path, vec!["dummy.txt".to_string()]).await.unwrap();
    let empty_msg_err = TauriApiClient::commit(&repo_path, "   \n\t  ", None, None).await;
    assert!(empty_msg_err.is_err(), "空白提交信息必须报错");
    assert_eq!(
        empty_msg_err.unwrap_err().code,
        GitErrorCode::EmptyCommitMessage,
        "必须返回 EmptyCommitMessage 错误码"
    );
    // 清理 dummy 文件
    TauriApiClient::unstage_files(&repo_path, vec!["dummy.txt".to_string()]).await.unwrap();
    sandbox.remove_file("dummy.txt");

    // Case 3: 0 字节空文件识别
    sandbox.write_file("zero_byte.txt", "");
    let status_zero = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert!(
        status_zero.untracked.iter().any(|f| f.path == "zero_byte.txt"),
        "0字节文件必须能识别为 Untracked"
    );
    sandbox.remove_file("zero_byte.txt");

    // Case 4: 工作区物理删除文件识别与暂存
    sandbox.remove_file("HOTFIX.md");
    let status_del = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert!(
        status_del.unstaged.iter().any(|f| f.path == "HOTFIX.md" && f.status == FileDeltaStatus::Deleted),
        "物理删除文件必须在 unstaged 中标记为 Deleted"
    );
    TauriApiClient::stage_files(&repo_path, vec!["HOTFIX.md".to_string()]).await.unwrap();
    let status_staged_del = TauriApiClient::get_status(&repo_path).await.unwrap();
    assert!(
        status_staged_del.staged.iter().any(|f| f.path == "HOTFIX.md" && f.status == FileDeltaStatus::Deleted),
        "暂存删除后必须在 staged 中标记为 Deleted"
    );
    // 恢复该文件
    TauriApiClient::unstage_files(&repo_path, vec!["HOTFIX.md".to_string()]).await.unwrap();
    TauriApiClient::discard_changes(&repo_path, vec!["HOTFIX.md".to_string()]).await.unwrap();
    assert!(sandbox.path.join("HOTFIX.md").exists(), "discard 恢复已删除文件成功");

    // Case 5: 缺少仓库路径参数时的边界校验
    let missing_path_err = open_repository(String::new()).await;
    assert!(missing_path_err.is_err());
    assert_eq!(missing_path_err.unwrap_err().code, GitErrorCode::RepoNotFound);

    println!("  -> Phase 14 通过: 全部极端边界条件（空提交、空说明、0字节、文件删除、空参数）防线稳固。\n");

    println!("=======================================================");
    println!(">>> 所有 E2E 生命周期测试阶段全部圆满通过！(14/14 PASS)");
    println!("=======================================================\n");
}

#[tokio::main]
async fn main() {
    run_full_lifecycle_e2e().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_full_git_lifecycle_integration() {
        run_full_lifecycle_e2e().await;
    }
}
