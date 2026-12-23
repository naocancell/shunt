use serde::{Deserialize, Serialize};

/// 仓库当前操作状态（用于前端展示合并/变基/拣选/回滚进度横幅与中止入口）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RepoState {
    #[default]
    Clean,
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

/// 仓库基础信息元数据
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepositoryInfo {
    /// 仓库根目录绝对路径
    pub path: String,
    /// 仓库展示名称（通常为目录名）
    pub name: String,
    /// 当前检出分支名（如 "main"）
    pub current_branch: Option<String>,
    /// 当前 HEAD 提交完整 SHA
    pub head_commit_sha: Option<String>,
    /// 是否处于游离 HEAD（Detached HEAD）状态
    pub is_detached: bool,
    /// 仓库是否为空（尚无任何提交）
    pub is_empty: bool,
    /// 仓库当前操作中间态（Clean/Merge/Rebase/CherryPick/Revert）
    #[serde(default)]
    pub repo_state: RepoState,
}

/// 仓库配置的提交身份（user.name / user.email），缺失时为 None
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RepoSignature {
    pub name: Option<String>,
    pub email: Option<String>,
}

/// 分支项目详情
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BranchItem {
    /// 分支全名或简短名
    pub name: String,
    /// 是否为当前正在使用的分支
    pub is_current: bool,
    /// 是否为远程追踪分支
    pub is_remote: bool,
    /// 目标提交 SHA
    pub target_commit_sha: Option<String>,
    /// 关联的上游分支名（如 "origin/main"），无关联时为 None
    #[serde(default)]
    pub upstream: Option<String>,
    /// 本地相对上游超前的提交数（待推送）
    #[serde(default)]
    pub ahead: usize,
    /// 本地相对上游落后的提交数（待拉取，以上次 fetch 为准）
    #[serde(default)]
    pub behind: usize,
}

/// 仓库分支清单
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchList {
    /// 当前分支名
    pub current_branch: Option<String>,
    /// 本地分支名称列表（与前端 string[] 契约 100% 对齐）
    pub local_branches: Vec<String>,
    /// 远程分支名称列表（与前端 string[] 契约 100% 对齐）
    pub remote_branches: Vec<String>,
    /// 扩展元数据：本地分支项目详情（向后兼容与扩展保留）
    #[serde(default)]
    pub local_branch_items: Vec<BranchItem>,
}

/// 文件变动状态枚举
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FileDeltaStatus {
    /// 内容已修改
    Modified,
    /// 新增条目
    Added,
    /// 条目已被删除
    Deleted,
    /// 文件重命名
    Renamed,
    /// 文件拷贝
    Copied,
    /// 未跟踪新文件
    Untracked,
    /// 存在合并冲突
    Conflicted,
}

/// 文件变动条目
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileStatusItem {
    /// 文件相对路径（规范化使用正斜杠 /）
    pub path: String,
    /// 旧文件路径（重命名场景下有效）
    pub old_path: Option<String>,
    /// 变动类型
    pub status: FileDeltaStatus,
    /// 是否属于暂存区（Index）变动
    pub is_staged: bool,
}

/// 仓库完整工作区与暂存区状态
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoStatus {
    /// 暂存区文件列表
    pub staged: Vec<FileStatusItem>,
    /// 未暂存但已跟踪的修改列表（为兼容旧测试，冲突项仍保留在此列表并同步出现在 conflicted 中）
    pub unstaged: Vec<FileStatusItem>,
    /// 未跟踪的新文件列表
    pub untracked: Vec<FileStatusItem>,
    /// 独立冲突文件列表（便于 VS Code Merge Changes 分组展示）
    #[serde(default)]
    pub conflicted: Vec<FileStatusItem>,
    /// 工作区与暂存区是否完全干净
    pub is_clean: bool,
    /// 是否存在冲突文件
    pub has_conflicts: bool,
}

/// Diff 行类型
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DiffLineType {
    /// 上下文未变更行
    Context,
    /// 新增行
    Addition,
    /// 删除行
    Deletion,
}

/// Diff 单行数据
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffLine {
    /// 变更行类型
    pub line_type: DiffLineType,
    /// 旧文件对应行号（若适用）
    pub old_lineno: Option<u32>,
    /// 新文件对应行号（若适用）
    pub new_lineno: Option<u32>,
    /// 行文本内容
    pub content: String,
}

/// Diff 变更块（Hunk）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffHunk {
    /// Hunk 标头（例如 @@ -1,4 +1,6 @@）
    pub header: String,
    /// 旧文件起始行号
    pub old_start: u32,
    /// 旧文件总行数
    pub old_lines: u32,
    /// 新文件起始行号
    pub new_start: u32,
    /// 新文件总行数
    pub new_lines: u32,
    /// 该 Hunk 内包含的具体行数据列表
    pub lines: Vec<DiffLine>,
}

/// 单个文件的完整 Unified Diff 差异
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileDiff {
    /// 文件路径
    pub file_path: String,
    /// 旧文件路径
    pub old_file_path: Option<String>,
    /// 是否为二进制文件
    pub is_binary: bool,
    /// 新增总行数
    pub additions: usize,
    /// 删除总行数
    pub deletions: usize,
    /// 包含的变更块列表
    pub hunks: Vec<DiffHunk>,
    /// 是否因体积/行数超过保护阈值而被截断
    #[serde(default)]
    pub is_truncated: bool,
    /// 原始总 Diff 行数（含被截断部分）
    #[serde(default)]
    pub total_lines: usize,
}

/// 提交图谱连线数据（连接子提交与父提交）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommitGraphConnection {
    /// 目标父提交完整 SHA
    pub parent_sha: String,
    /// 起始提交所在车道编号
    pub from_lane: usize,
    /// 目标父提交所在车道编号
    pub to_lane: usize,
}

/// 提交关联的引用徽章（分支、远程、标签或 HEAD）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitCommitRef {
    /// 引用显示名称（例如 "main", "origin/feat", "v1.0"）
    pub name: String,
    /// 是否为 HEAD 指针
    pub is_head: bool,
    /// 是否为远程分支
    pub is_remote: bool,
    /// 是否为标签（Tag）
    pub is_tag: bool,
}

/// 提交图谱节点模型
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommitNode {
    /// 完整 40 位十六进制 SHA
    pub sha: String,
    /// 7 位短 SHA
    pub short_sha: String,
    /// 提交概要（首行）
    pub summary: String,
    /// 完整提交说明
    pub message: String,
    /// 作者姓名
    pub author_name: String,
    /// 作者邮箱
    pub author_email: String,
    /// 提交时间戳（Unix 秒数）
    pub timestamp: i64,
    /// 父提交 SHA 列表（0个为根，1个为线性，>=2个为合并提交）
    pub parent_shas: Vec<String>,
    /// 计算分配的视觉拓扑车道（从 0 开始）
    pub lane: usize,
    /// 与父提交的连线路由集合
    pub connections: Vec<CommitGraphConnection>,
    /// 挂载在该提交上的所有引用徽章
    pub refs: Vec<GitCommitRef>,
}

/// 分页提交历史结构
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitHistoryPage {
    /// 提交节点集合
    pub commits: Vec<CommitNode>,
    /// 历史总提交数
    pub total: usize,
    /// 当前分页偏移量
    pub offset: usize,
    /// 单页加载大小上限
    pub limit: usize,
    /// 是否还有更多历史提交
    pub has_more: bool,
}

/// 提交中发生变动的文件详情
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommitChangedFile {
    /// 文件路径
    pub path: String,
    /// 旧路径（重命名场景）
    pub old_path: Option<String>,
    /// 变动状态
    pub status: FileDeltaStatus,
    /// 该文件新增行数
    pub additions: usize,
    /// 该文件删除行数
    pub deletions: usize,
    /// 是否为二进制文件
    #[serde(default)]
    pub is_binary: bool,
}

/// 单个提交的详细信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitDetail {
    /// 完整 SHA
    pub sha: String,
    /// 短 SHA
    pub short_sha: String,
    /// 作者姓名
    pub author_name: String,
    /// 作者邮箱
    pub author_email: String,
    /// 提交者姓名
    pub committer_name: String,
    /// 提交者邮箱
    pub committer_email: String,
    /// 提交时间戳
    pub timestamp: i64,
    /// 完整提交信息
    pub message: String,
    /// 父提交 SHA 列表
    pub parent_shas: Vec<String>,
    /// 变动文件列表
    pub changed_files: Vec<CommitChangedFile>,
    /// 总新增行数
    pub total_additions: usize,
    /// 总删除行数
    pub total_deletions: usize,
    /// 是否为合并提交（父提交数 > 1）
    #[serde(default)]
    pub is_merge: bool,
    /// 当前变更文件列表对比所采用的基准父提交 SHA
    #[serde(default)]
    pub compared_parent_sha: Option<String>,
}

/// 冲突解决策略枚举
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConflictStrategy {
    /// 采用当前分支版本（Stage 2）
    Ours,
    /// 采用传入分支版本（Stage 3）
    Theirs,
    /// 同时保留双方改动
    Both,
    /// 使用用户编辑后的自定义文本
    Custom,
}

/// 冲突文件的四路内容（祖先/当前/传入/工作区合并标记文本）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConflictFileContent {
    pub path: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub merged: String,
    pub is_binary: bool,
}

/// Reset 重置模式枚举
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

/// 高阶 Git 操作统一结果（Merge / Cherry-pick / Revert / Reset）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OperationResult {
    pub success: bool,
    pub has_conflicts: bool,
    pub message: String,
}

/// Tag 标签详情结构（支持轻量与附注标签）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagItem {
    pub name: String,
    pub target_sha: String,
    pub is_annotated: bool,
    pub message: Option<String>,
    pub tagger_name: Option<String>,
    pub timestamp: Option<i64>,
}

/// 结构化 Stash 储藏条目
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StashEntry {
    pub index: usize,
    pub ref_name: String,
    pub sha: String,
    pub branch: String,
    pub message: String,
    pub timestamp: i64,
}

/// 仓库变更监听事件载荷（对应前端事件 `git://repo-changed`）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RepoChangedEvent {
    pub repo_path: String,
    /// "workdir" | "index" | "refs" | "all"
    pub kind: String,
    pub timestamp: i64,
}
