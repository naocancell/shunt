use std::process::Command;
use crate::git::error::{GitError, GitErrorCode};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Windows 控制台窗口静默标志 (CREATE_NO_WINDOW = 0x08000000)
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 创建配置好的 Git 命令实例，在 Windows 下静默执行无黑框闪烁
pub fn create_git_command(repo_path: &str) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path);
    // 防止中文路径或特殊字符被八进制转义
    cmd.arg("-c").arg("core.quotepath=false");

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// 执行 Git 命令并获取标准输出文本，失败时转换为 GitError
pub fn run_git_cli(repo_path: &str, args: &[&str]) -> Result<String, GitError> {
    let mut cmd = create_git_command(repo_path);
    cmd.args(args);

    let output = cmd.output().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IoError,
            format!("执行 Git 命令失败: git {}", args.join(" ")),
            e.to_string(),
        )
    })?;

    if output.status.success() {
        String::from_utf8(output.stdout).map_err(|e| {
            GitError::with_details(
                GitErrorCode::Git2Error,
                "Git 输出包含非有效 UTF-8 字符",
                e.to_string(),
            )
        })
    } else {
        let err_msg = String::from_utf8_lossy(&output.stderr).to_string();
        Err(GitError::with_details(
            GitErrorCode::Git2Error,
            format!("Git 命令返回非零退出码: {}", output.status),
            err_msg,
        ))
    }
}

/// 检查宿主系统是否已安装且可在 PATH 中找到 git CLI
pub fn is_git_cli_available() -> bool {
    let mut cmd = Command::new("git");
    cmd.arg("--version");
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}
