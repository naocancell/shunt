pub mod cli_fallback;
pub mod diff_generator;
pub mod error;
pub mod graph_builder;
pub mod repo_manager;
pub mod staging_engine;
pub mod status_tracker;
pub mod types;
pub mod workspace;
pub mod remote_and_branch;

// 重导出核心类型与函数
pub use error::{GitError, GitErrorCode};
pub use types::*;
