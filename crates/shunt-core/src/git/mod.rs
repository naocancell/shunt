pub mod cli_fallback;
pub mod conflict;
pub mod diff_generator;
pub mod error;
pub mod graph_builder;
pub mod operations;
pub mod path_utils;
pub mod remote_and_branch;
pub mod repo_manager;
pub mod staging_engine;
pub mod status_tracker;
pub mod types;
pub mod watcher;
pub mod workspace;

// 重导出核心类型与函数
pub use error::{GitError, GitErrorCode};
pub use types::*;
