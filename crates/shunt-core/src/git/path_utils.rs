use std::fs;
use std::path::{Component, Path, PathBuf};
use crate::git::error::{GitError, GitErrorCode};

/// 检查是否为 Windows 保留设备名称（DOS 保留设备名，如 CON, NUL, COM1 等）
/// 同步清洗 Windows 会静默忽略的尾部点号与空格（如 "CON .txt"、"aux.."）
pub fn is_reserved_dos_name(name: &str) -> bool {
    let trimmed = name.trim_end_matches([' ', '.']);
    if trimmed.is_empty() {
        return true;
    }
    let stem = match trimmed.find('.') {
        Some(idx) => trimmed[..idx].trim_end_matches([' ', '.']),
        None => trimmed,
    };
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

/// 构造统一的路径非法错误（使用 InvalidPath 错误码，保留标准前缀文案）
fn invalid_path_error(raw: &str) -> GitError {
    GitError::new(
        GitErrorCode::InvalidPath,
        format!("非法的文件相对路径: {}", raw),
    )
}

/// 严格校验给定的路径字符串是否为安全的仓库相对路径。
///
/// 校验规则：
/// 1. 不能为空或纯空白；
/// 2. 严禁包含空字节 '\0'；
/// 3. 严禁包含 Windows 驱动器盘符（跨平台显式检查 `^[a-zA-Z]:`）；
/// 4. 严禁以 `/` 或 `//`（UNC 网络前缀）开头；
/// 5. 必须是相对路径（`p.is_relative()` 为 true）；
/// 6. Path components 中只允许 Normal 和 CurDir (`.`)，严禁 Prefix、RootDir、ParentDir (`..`)；
/// 7. 严禁任何路径段为 `.git`（大小写不敏感，防止元数据目录自毁或被篡改）；
/// 8. 严禁包含 Windows DOS 保留设备名或以尾部点/空格构造的非法段；
/// 9. 必须包含至少一个 Normal 组件（杜绝 `.`、`./`、`.\` 等工作区自毁攻击）。
///
/// 返回规范化（去冗余 `.`、正斜杠 `/` 分隔）的安全相对路径字符串。
pub fn validate_relative_path(raw: &str) -> Result<String, GitError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(invalid_path_error(raw));
    }

    let normalized = trimmed.replace('\\', "/");

    // 跨平台显式检查 Windows 盘符（如 C:、C:foo.txt 等）
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(invalid_path_error(raw));
    }

    // 跨平台防范 Unix 绝对路径、Windows 根相对路径及 UNC 共享路径
    if normalized.starts_with('/') {
        return Err(invalid_path_error(raw));
    }

    let path = Path::new(&normalized);
    if !path.is_relative() {
        return Err(invalid_path_error(raw));
    }

    let mut safe_parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                return Err(invalid_path_error(raw));
            }
            Component::CurDir => continue,
            Component::Normal(part) => {
                let part_str = part.to_string_lossy();
                let cleaned_edge = part_str.trim_end_matches([' ', '.']);
                // 严禁接触任意层级的 .git 目录（含大小写变体与 Windows 尾部点空格绕过）
                if part_str.eq_ignore_ascii_case(".git")
                    || cleaned_edge.eq_ignore_ascii_case(".git")
                {
                    return Err(invalid_path_error(raw));
                }
                // 注意保留由多个纯点号组成的合法文件名（如 "..."），但拦截带空格的非法尾部与 DOS 保留名
                if !part_str.chars().all(|c| c == '.') && is_reserved_dos_name(&part_str) {
                    return Err(invalid_path_error(raw));
                }
                safe_parts.push(part_str.to_string());
            }
        }
    }

    if safe_parts.is_empty() {
        return Err(invalid_path_error(raw));
    }

    Ok(safe_parts.join("/"))
}

/// 校验路径是否为严格限定在 Git 仓库工作区内部的安全相对路径（统一复用 validate_relative_path）
pub fn is_safe_rel_path(p: &Path) -> bool {
    validate_relative_path(&p.to_string_lossy()).is_ok()
}

/// 检查目标路径或其任一中间祖先目录是否为符号链接（防止 symlink / NTFS junction 越界逃逸）
pub fn contains_symlink_ancestor(workdir: &Path, clean_rel: &str) -> bool {
    let mut current = workdir.to_path_buf();
    let parts: Vec<&str> = clean_rel.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return false;
    }
    // 检查中间祖先目录是否为 symlink（最后一级本身可由调用方按文件/链接自身单独处理）
    for part in &parts[..parts.len() - 1] {
        current.push(part);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if meta.file_type().is_symlink() {
                return true;
            }
        }
    }
    false
}

/// 判断路径本身是否为符号链接（不跟随目标）
pub fn is_path_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// 安全解析工作区目标文件的绝对路径并校验边界（词法 + 祖先符号链接 + 规范化前缀纵深防御）。
pub fn resolve_safe_workdir_path(
    workdir: &Path,
    raw: &str,
) -> Result<(String, PathBuf), GitError> {
    let clean_rel = validate_relative_path(raw)?;
    let full_path = workdir.join(Path::new(&clean_rel));

    // 1. 词法前缀断言
    if !full_path.starts_with(workdir) || full_path == workdir {
        return Err(invalid_path_error(raw));
    }

    // 2. 防止通过工作区内指向外部的符号链接目录逃逸
    if contains_symlink_ancestor(workdir, &clean_rel) {
        return Err(invalid_path_error(raw));
    }

    // 3. 若目标文件/目录本身非符号链接且已存在，验证规范化真实路径仍在 workdir 之内
    if !is_path_symlink(&full_path) && full_path.exists() {
        if let (Ok(canon_work), Ok(canon_target)) = (workdir.canonicalize(), full_path.canonicalize())
        {
            if !canon_target.starts_with(&canon_work) || canon_target == canon_work {
                return Err(invalid_path_error(raw));
            }
        }
    }

    Ok((clean_rel, full_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_path_vectors_including_git_and_dos_edge_cases() {
        let safe_vectors = [
            "file.txt",
            "src/main.rs",
            "src\\main.rs",
            "./file.txt",
            ".\\file.txt",
            "nested/dir/.gitignore",
            "测试文件.txt",
            "源码/模块.rs",
            "file with spaces.txt",
            "...",
            "pages/[id].tsx",
        ];

        for path in &safe_vectors {
            assert!(
                is_safe_rel_path(Path::new(path)),
                "合法路径应该被判定为安全: {}",
                path
            );
            assert!(
                validate_relative_path(path).is_ok(),
                "合法路径应该验证成功: {}",
                path
            );
        }

        let attack_vectors = [
            // 目录穿越
            "../evil.txt",
            "..\\evil.txt",
            "../../evil.txt",
            "sub/../evil.txt",
            "sub/../../evil.txt",
            "foo/bar/../../../evil.txt",
            "evil.txt/..",
            "..",
            ".\\..\\evil.txt",
            // Windows 绝对路径
            "C:\\Windows\\temp\\evil.txt",
            "C:/Windows/temp/evil.txt",
            "c:\\test.txt",
            // 驱动器相对路径
            "C:foo.txt",
            "C:..\\foo.txt",
            "C:",
            // 跨盘符路径
            "D:\\some\\file.txt",
            // 根目录绝对路径
            "/etc/passwd",
            "\\Windows\\temp\\evil.txt",
            "/Windows/temp/evil.txt",
            "/",
            "\\",
            // UNC 与特殊前缀
            "\\\\server\\share\\file.txt",
            "//server/share/file.txt",
            "\\\\?\\C:\\evil.txt",
            "\\\\?\\UNC\\server\\share\\file.txt",
            "\\\\.\\COM1",
            // 空字节注入
            "evil\0.txt",
            "foo/\0/bar",
            "\0",
            // 空与纯空白
            "",
            "   ",
            // 仓库根目录引用（防自毁）
            ".",
            "./",
            ".\\",
            "./.",
            // .git 元数据目录保护（含大小写与嵌套）
            ".git",
            ".GIT",
            ".git/HEAD",
            ".git/config",
            "sub/.git/index",
            ".git.",
            // DOS 保留名称与尾部点/空格变体
            "CON",
            "prn",
            "aux.txt",
            "nul",
            "com1",
            "lpt9.dat",
            "CON .txt",
            "aux..",
        ];

        for path in &attack_vectors {
            assert!(
                !is_safe_rel_path(Path::new(path)),
                "攻击/越界路径应该被拒绝: {}",
                path
            );
            let res = validate_relative_path(path);
            assert!(res.is_err(), "攻击/越界路径应该返回 Err: {}", path);
            let err = res.unwrap_err();
            assert_eq!(err.code, GitErrorCode::InvalidPath);
            assert!(
                err.message.starts_with("非法的文件相对路径"),
                "错误消息必须以 '非法的文件相对路径' 起始，当前为: {}",
                err.message
            );
        }
    }

    #[test]
    fn test_resolve_safe_workdir_path() {
        let temp_dir = tempfile::tempdir().unwrap();
        let workdir = temp_dir.path();

        let (rel, full) = resolve_safe_workdir_path(workdir, "src/lib.rs").unwrap();
        assert_eq!(rel, "src/lib.rs");
        assert_eq!(full, workdir.join("src/lib.rs"));

        let (rel, full) =
            resolve_safe_workdir_path(workdir, r"src\components\Button.tsx").unwrap();
        assert_eq!(rel, "src/components/Button.tsx");
        assert_eq!(full, workdir.join("src/components/Button.tsx"));

        let err = resolve_safe_workdir_path(workdir, "../../outside.txt").unwrap_err();
        assert_eq!(err.code, GitErrorCode::InvalidPath);

        let err_git = resolve_safe_workdir_path(workdir, ".git").unwrap_err();
        assert_eq!(err_git.code, GitErrorCode::InvalidPath);

        let err_root = resolve_safe_workdir_path(workdir, ".").unwrap_err();
        assert_eq!(err_root.code, GitErrorCode::InvalidPath);
    }
}
