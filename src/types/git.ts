/**
 * Git 领域模型及 IPC 通信强类型定义文件
 * 完全镜像 Rust 端基于 git2 与 serde 的数据传输契约 (DTO)
 */

// 统一错误代码枚举
export type GitErrorCode =
  | 'REPO_NOT_FOUND'
  | 'INVALID_GIT_REPO'
  | 'INDEX_LOCKED'
  | 'EMPTY_INDEX'
  | 'EMPTY_COMMIT_MESSAGE'
  | 'FILE_NOT_FOUND'
  | 'FILE_LOCKED'
  | 'COMMIT_NOT_FOUND'
  | 'BRANCH_NOT_FOUND'
  | 'GIT2_ERROR'
  | 'IO_ERROR'
  | 'UNKNOWN';

// 统一错误结构
export interface GitError {
  code: GitErrorCode;
  message: string;
  details?: string;
}

// 仓库元信息
export interface RepositoryInfo {
  path: string;
  name: string;
  current_branch: string | null;
  head_commit_sha: string | null;
  is_detached: boolean;
  is_empty: boolean;
}

// 单个分支条目对象（兼容 Rust 端 BranchItem 结构契约）
export interface BranchItem {
  name: string;
  is_current?: boolean;
  is_remote?: boolean;
  target_commit_sha?: string | null;
}

// 分支信息集合（兼容 string 列表与 BranchItem 对象列表）
export interface BranchList {
  current_branch: string | null;
  local_branches: (string | BranchItem)[];
  remote_branches: (string | BranchItem)[];
}

// 单文件差异状态
export type FileDeltaStatus =
  | 'MODIFIED'
  | 'ADDED'
  | 'DELETED'
  | 'RENAMED'
  | 'COPIED'
  | 'UNTRACKED'
  | 'CONFLICTED';

// 单个文件变动条目
export interface FileStatusItem {
  path: string;
  old_path?: string | null;
  status: FileDeltaStatus;
  is_staged: boolean;
}

// 仓库工作区与暂存区综合状态
export interface RepoStatus {
  staged: FileStatusItem[];
  unstaged: FileStatusItem[];
  untracked: FileStatusItem[];
  is_clean: boolean;
  has_conflicts: boolean;
}

// Diff 行类型
export type DiffLineType = 'CONTEXT' | 'ADDITION' | 'DELETION';

// Diff 行条目
export interface DiffLine {
  line_type: DiffLineType;
  old_lineno: number | null;
  new_lineno: number | null;
  content: string;
}

// Diff 块（Hunk）
export interface DiffHunk {
  header: string;
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: DiffLine[];
}

// 单文件 Unified Diff
export interface FileDiff {
  file_path: string;
  old_file_path?: string | null;
  is_binary: boolean;
  additions: number;
  deletions: number;
  hunks: DiffHunk[];
}

// 提交图谱拓扑车道连线
export interface CommitGraphConnection {
  parent_sha: string;
  from_lane: number;
  to_lane: number;
}

// 引用标签/分支指示器
export interface GitCommitRef {
  name: string;
  is_head: boolean;
  is_remote: boolean;
  is_tag: boolean;
}

// 单个提交节点（含拓扑排布与车道信息）
export interface CommitNode {
  sha: string;
  short_sha: string;
  summary: string;
  message: string;
  author_name: string;
  author_email: string;
  timestamp: number;
  parent_shas: string[];
  lane: number;
  connections: CommitGraphConnection[];
  refs: GitCommitRef[];
}

// 提交历史分页列表
export interface CommitHistoryPage {
  commits: CommitNode[];
  total: number;
  offset: number;
  limit: number;
  has_more: boolean;
}

// 提交变动的文件列表项
export interface CommitChangedFile {
  path: string;
  old_path?: string | null;
  status: FileDeltaStatus;
  additions: number;
  deletions: number;
}

// 提交详情（含完整说明、父提交及文件变动统计）
export interface CommitDetail {
  sha: string;
  short_sha: string;
  author_name: string;
  author_email: string;
  committer_name: string;
  committer_email: string;
  timestamp: number;
  message: string;
  parent_shas: string[];
  changed_files: CommitChangedFile[];
  total_additions: number;
  total_deletions: number;
}
