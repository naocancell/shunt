use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use crate::git::error::{GitError, GitErrorCode};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Windows 控制台窗口静默标志 (CREATE_NO_WINDOW = 0x08000000)
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 默认 Git CLI 执行超时时间（60 秒）
pub const DEFAULT_GIT_CLI_TIMEOUT: Duration = Duration::from_secs(60);

/// 创建配置好的 Git 命令实例：
/// 1. 在 Windows 下静默执行无黑框闪烁；
/// 2. 注入非交互式环境变量，防止凭据弹窗或终端等待假死；
/// 3. 强制 `LC_ALL=C` / `LANG=C`，保证英文输出解析稳定不受系统语言影响；
/// 4. 仅在用户未配置自定义 `GIT_SSH_COMMAND` 时注入默认 BatchMode，避免破坏私钥/跳板机设置。
pub fn create_git_command(repo_path: &str) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_path);
    // 防止中文路径或特殊字符被八进制转义
    cmd.arg("-c").arg("core.quotepath=false");

    // 强制标准英文输出，确保错误文案与状态解析跨语言一致
    cmd.env("LC_ALL", "C");
    cmd.env("LANG", "C");

    // 屏蔽交互式终端提示与凭据弹窗，防止进程无限期挂起
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GCM_INTERACTIVE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// 执行 Git 命令并获取标准输出文本，默认 60s 超时保护
pub fn run_git_cli(repo_path: &str, args: &[&str]) -> Result<String, GitError> {
    run_git_cli_with_timeout(repo_path, args, DEFAULT_GIT_CLI_TIMEOUT)
}

/// 执行 Git 命令并获取标准输出文本，支持显式指定超时时间与非交互运行
pub fn run_git_cli_with_timeout(
    repo_path: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, GitError> {
    run_git_cli_internal(repo_path, args, None, timeout)
}

/// 执行 Git 命令并向标准输入写入数据（用于 `git apply` 等 Hunk 级补丁操作）
pub fn run_git_cli_with_stdin(
    repo_path: &str,
    args: &[&str],
    stdin_bytes: &[u8],
    timeout: Duration,
) -> Result<String, GitError> {
    run_git_cli_internal(repo_path, args, Some(stdin_bytes), timeout)
}

/// 内部统一执行器：支持可选 stdin、双线程排空 stdout/stderr 防死锁、指数退避轮询与超时强杀
fn run_git_cli_internal(
    repo_path: &str,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
) -> Result<String, GitError> {
    let mut cmd = create_git_command(repo_path);
    cmd.args(args);
    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        GitError::with_details(
            GitErrorCode::IoError,
            format!("启动 Git 命令失败: git {}", args.join(" ")),
            e.to_string(),
        )
    })?;

    // 写入标准输入并立即关闭管道以发送 EOF
    if let Some(payload) = stdin_bytes {
        if let Some(mut stdin_pipe) = child.stdin.take() {
            let owned = payload.to_vec();
            std::thread::spawn(move || {
                let _ = stdin_pipe.write_all(&owned);
                let _ = stdin_pipe.flush();
            });
        }
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let (tx_out, rx_out) = mpsc::channel();
    let (tx_err, rx_err) = mpsc::channel();

    let h_out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        let _ = tx_out.send(buf);
    });

    let h_err = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        let _ = tx_err.send(buf);
    });

    let start = Instant::now();
    let mut exited = false;
    let mut exit_status = None;
    let mut sleep_ms: u64 = 2;

    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(status)) => {
                exited = true;
                exit_status = Some(status);
                break;
            }
            Ok(None) => {
                let remaining = timeout.saturating_sub(start.elapsed());
                let step = Duration::from_millis(sleep_ms).min(remaining);
                if !step.is_zero() {
                    std::thread::sleep(step);
                }
                sleep_ms = (sleep_ms * 2).min(50);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError::with_details(
                    GitErrorCode::IoError,
                    "等待 Git 进程退出状态异常",
                    e.to_string(),
                ));
            }
        }
    }

    if !exited {
        let _ = child.kill();
        let _ = child.wait(); // 收割退出状态以防僵尸进程
        return Err(GitError::with_details(
            GitErrorCode::Timeout,
            format!("Git 命令执行超时（超过 {:?}）已强制终止", timeout),
            format!("git {}", args.join(" ")),
        ));
    }

    let _ = h_out.join();
    let _ = h_err.join();

    let stdout_bytes = rx_out.recv().unwrap_or_default();
    let stderr_bytes = rx_err.recv().unwrap_or_default();

    let status = exit_status.unwrap();
    if status.success() {
        Ok(String::from_utf8_lossy(&stdout_bytes).to_string())
    } else {
        let err_msg = String::from_utf8_lossy(&stderr_bytes).to_string();
        let out_msg = String::from_utf8_lossy(&stdout_bytes).to_string();
        let combined = if err_msg.trim().is_empty() {
            out_msg
        } else {
            err_msg
        };
        Err(GitError::with_details(
            GitErrorCode::Git2Error,
            format!("Git 命令返回非零退出码: {}", status),
            combined,
        ))
    }
}

/// 检查宿主系统是否已安装且可在 PATH 中找到 git CLI
pub fn is_git_cli_available() -> bool {
    let mut cmd = Command::new("git");
    cmd.arg("--version");
    cmd.stdin(Stdio::null());
    cmd.env("LC_ALL", "C");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GCM_INTERACTIVE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}
