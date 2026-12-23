//! Shunt 纯 Rust 核心引擎
//!
//! 不依赖任何桌面端框架（如 Tauri 或 GPUI），提供完整的 Git 仓库读取、状态追踪、
//! 暂存与 Hunk 操作、原子提交、Diff 生成、提交图谱构建、分支/远端/Stash、
//! 冲突解决、Tag/Reset/Cherry-pick/Revert 以及无框架回调式文件监听能力。

pub mod commands;
pub mod git;

// 在顶层重导出 git 模块中的核心类型与错误定义，同时保留 `shunt_core::git::*` 与 `shunt_core::commands::*`
pub use git::{
    cli_fallback, conflict, diff_generator, error, graph_builder, operations, path_utils,
    remote_and_branch, repo_manager, staging_engine, status_tracker, types, watcher, workspace,
};
pub use git::error::{GitError, GitErrorCode};
pub use git::types::*;
