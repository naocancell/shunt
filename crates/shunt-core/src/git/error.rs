use serde::{Deserialize, Serialize};

/// Git 错误代码枚举，严格对应需求与前端冻结契约规范
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GitErrorCode {
    /// 路径不存在
    RepoNotFound,
    /// 非法或无效的 Git 仓库
    InvalidGitRepo,
    /// 非法相对路径或路径穿越/保留目录拦截
    InvalidPath,
    /// 暂存区索引被锁定（如 index.lock 存在）
    IndexLocked,
    /// 暂存区为空，无法生成有效提交
    EmptyIndex,
    /// 提交说明为空
    EmptyCommitMessage,
    /// 目标文件未找到
    FileNotFound,
    /// 文件被操作系统或外部进程锁定
    FileLocked,
    /// 目标 Commit 未找到
    CommitNotFound,
    /// 目标分支未找到
    BranchNotFound,
    /// 分支包含未合并提交，无法安全删除
    BranchNotMerged,
    /// 存在合并/拣选/回滚冲突
    MergeConflict,
    /// 目标标签已存在
    TagExists,
    /// 工作区存在未提交改动导致操作受阻
    DirtyWorktree,
    /// 仓库正处于合并/变基等未完成中间状态
    OperationInProgress,
    /// 底层 git2 库原生错误
    Git2Error,
    /// 系统 I/O 错误
    IoError,
    /// 执行命令超时
    Timeout,
    /// 未知异常
    Unknown,
}

/// 统一 Git 错误响应结构体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitError {
    pub code: GitErrorCode,
    pub message: String,
    pub details: Option<String>,
}

impl GitError {
    /// 创建新的 GitError 实例
    pub fn new(code: GitErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    /// 创建带有详细错误信息的 GitError 实例
    pub fn with_details(
        code: GitErrorCode,
        message: impl Into<String>,
        details: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            details: Some(details.into()),
        }
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(ref details) = self.details {
            write!(f, "[{:?}] {}: {}", self.code, self.message, details)
        } else {
            write!(f, "[{:?}] {}", self.code, self.message)
        }
    }
}

impl std::error::Error for GitError {}

impl From<git2::Error> for GitError {
    fn from(err: git2::Error) -> Self {
        let code = match err.code() {
            git2::ErrorCode::NotFound => GitErrorCode::FileNotFound,
            git2::ErrorCode::Locked => GitErrorCode::IndexLocked,
            git2::ErrorCode::Conflict => GitErrorCode::MergeConflict,
            git2::ErrorCode::InvalidSpec => GitErrorCode::InvalidGitRepo,
            _ => GitErrorCode::Git2Error,
        };
        GitError::with_details(
            code,
            err.message().to_string(),
            format!("git2 error class: {:?}", err.class()),
        )
    }
}

impl From<std::io::Error> for GitError {
    fn from(err: std::io::Error) -> Self {
        let code = match err.kind() {
            std::io::ErrorKind::NotFound => GitErrorCode::FileNotFound,
            std::io::ErrorKind::PermissionDenied => GitErrorCode::FileLocked,
            _ => GitErrorCode::IoError,
        };
        GitError::with_details(code, err.to_string(), format!("{:?}", err.kind()))
    }
}
