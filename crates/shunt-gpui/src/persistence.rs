//! 应用 UI 状态 JSON 持久化（对应迁移规格书 2.3 节的全部 10 个键与 clamp 规则）

use crate::theme::AppThemeMode;
use shunt_core::RepositoryInfo;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 最近打开仓库最大保留条数
pub const MAX_REPOSITORIES: usize = 100;

/// 分栏默认值与合法区间（px）
pub const DEFAULT_SPLIT_SIDEBAR: f32 = 252.0;
pub const MIN_SPLIT_SIDEBAR: f32 = 200.0;
pub const MAX_SPLIT_SIDEBAR: f32 = 380.0;

pub const DEFAULT_SPLIT_SCM: f32 = 340.0;
pub const MIN_SPLIT_SCM: f32 = 260.0;
pub const MAX_SPLIT_SCM: f32 = 500.0;

pub const MIN_SPLIT_GRAPH_DETAIL: f32 = 180.0;
pub const MAX_SPLIT_GRAPH_DETAIL: f32 = 640.0;

pub const DEFAULT_SPLIT_COMMIT_DETAIL: f32 = 340.0;
pub const MIN_SPLIT_COMMIT_DETAIL: f32 = 250.0;
pub const MAX_SPLIT_COMMIT_DETAIL: f32 = 560.0;

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 文件列表展示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileViewMode {
    #[default]
    Tree,
    List,
}

/// 差异对比视图模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffViewMode {
    #[default]
    Unified,
    Split,
}

/// 宽松反序列化主题模式：仅严格等于 `"light"` 时取 `Light`，其余一律回退 `Dark`
fn deserialize_theme_lenient<'de, D>(deserializer: D) -> Result<AppThemeMode, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(serde_json::Value::String(s)) if s == "light" => AppThemeMode::Light,
        _ => AppThemeMode::Dark,
    })
}

/// 宽松反序列化文件视图模式：仅严格等于 `"list"` 时取 `List`，其余一律回退 `Tree`
fn deserialize_file_view_lenient<'de, D>(deserializer: D) -> Result<FileViewMode, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(serde_json::Value::String(s)) if s == "list" => FileViewMode::List,
        _ => FileViewMode::Tree,
    })
}

/// 宽松反序列化差异视图模式：仅严格等于 `"split"` 时取 `Split`，其余一律回退 `Unified`
fn deserialize_diff_view_lenient<'de, D>(deserializer: D) -> Result<DiffViewMode, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(serde_json::Value::String(s)) if s == "split" => DiffViewMode::Split,
        _ => DiffViewMode::Unified,
    })
}

/// 宽松反序列化布尔值：仅严格等于 `true` 时取 `true`
fn deserialize_bool_lenient<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(matches!(val, Some(serde_json::Value::Bool(true))))
}

/// 宽松反序列化最近仓库列表：非数组回退为空数组，并跳过个别畸形条目
fn deserialize_repos_lenient<'de, D>(deserializer: D) -> Result<Vec<RepositoryInfo>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value::<RepositoryInfo>(item).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// 标准化仓库路径作为去重键（统一正斜杠、去除末尾斜杠、Windows 下忽略大小写）
fn repo_dedup_key(path: &str) -> String {
    let normalized = path.trim().replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// 将分栏宽度限制在 `[min, max]` 并取整；遇到 NaN/Inf 时回退默认值
fn clamp_split(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if !value.is_finite() {
        return default;
    }
    value.clamp(min, max).round()
}

/// 全局持久化 UI 状态（单一 JSON 文件承载全部 10 个键）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    #[serde(deserialize_with = "deserialize_repos_lenient")]
    pub repositories: Vec<RepositoryInfo>,
    pub workspace_root: Option<String>,
    #[serde(deserialize_with = "deserialize_theme_lenient")]
    pub theme: AppThemeMode,
    #[serde(deserialize_with = "deserialize_file_view_lenient")]
    pub file_view_mode: FileViewMode,
    #[serde(deserialize_with = "deserialize_diff_view_lenient")]
    pub diff_view_mode: DiffViewMode,
    #[serde(deserialize_with = "deserialize_bool_lenient")]
    pub sidebar_collapsed: bool,
    pub split_sidebar: f32,
    pub split_scm: f32,
    pub split_graph_detail: Option<f32>,
    pub split_commit_detail: f32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            repositories: Vec::new(),
            workspace_root: None,
            theme: AppThemeMode::Dark,
            file_view_mode: FileViewMode::Tree,
            diff_view_mode: DiffViewMode::Unified,
            sidebar_collapsed: false,
            split_sidebar: DEFAULT_SPLIT_SIDEBAR,
            split_scm: DEFAULT_SPLIT_SCM,
            split_graph_detail: None,
            split_commit_detail: DEFAULT_SPLIT_COMMIT_DETAIL,
        }
    }
}

impl UiState {
    /// 默认配置文件路径：`dirs::config_dir()/shunt/ui_state.json`
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("shunt").join("ui_state.json"))
    }

    /// 旧版配置文件路径（用于首次改名后无感平滑迁移旧用户偏好）
    fn legacy_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("my-git").join("ui_state.json"))
    }

    /// 从默认配置路径加载 UI 状态；若新路径不存在则回退读取旧版 `my-git` 配置，损坏时安全回退默认值
    pub fn load() -> Self {
        if let Some(path) = Self::default_path() {
            if path.exists() {
                return Self::load_from(&path);
            }
        }
        if let Some(legacy) = Self::legacy_path() {
            if legacy.exists() {
                return Self::load_from(&legacy);
            }
        }
        Self::default()
    }

    /// 从指定路径加载 UI 状态并执行规范化校验
    pub fn load_from(path: &Path) -> Self {
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut state: Self = serde_json::from_str(&content).unwrap_or_default();
        state.sanitize();
        state
    }

    /// 保存 UI 状态到默认路径（失败仅记录日志，不 panic）
    pub fn save(&self) {
        let Some(path) = Self::default_path() else {
            return;
        };
        if let Err(err) = self.save_to(&path) {
            eprintln!("保存 UI 状态失败 ({}): {err}", path.display());
        }
    }

    /// 以原子替换方式（先写同目录临时文件再 rename）保存 UI 状态到指定路径
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let mut clean = self.clone();
        clean.sanitize();

        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(dir) = parent {
            fs::create_dir_all(dir)?;
        }

        let json = serde_json::to_string_pretty(&clean)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ui_state.json");
        let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{file_name}.{}.{seq}.tmp", std::process::id());
        let tmp_path = match parent {
            Some(dir) => dir.join(tmp_name),
            None => PathBuf::from(tmp_name),
        };

        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, path)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        write_result
    }

    /// 规范化字段：去重并截断最近仓库、清理空白路径、按规格书区间 clamp 并取整分栏尺寸
    pub fn sanitize(&mut self) {
        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(self.repositories.len().min(MAX_REPOSITORIES));
        for repo in self.repositories.drain(..) {
            if repo.path.trim().is_empty() {
                continue;
            }
            let key = repo_dedup_key(&repo.path);
            if seen.insert(key) {
                deduped.push(repo);
                if deduped.len() >= MAX_REPOSITORIES {
                    break;
                }
            }
        }
        self.repositories = deduped;

        self.workspace_root = self
            .workspace_root
            .take()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        self.split_sidebar = clamp_split(
            self.split_sidebar,
            DEFAULT_SPLIT_SIDEBAR,
            MIN_SPLIT_SIDEBAR,
            MAX_SPLIT_SIDEBAR,
        );
        self.split_scm = clamp_split(
            self.split_scm,
            DEFAULT_SPLIT_SCM,
            MIN_SPLIT_SCM,
            MAX_SPLIT_SCM,
        );
        self.split_graph_detail = self.split_graph_detail.and_then(|v| {
            if v.is_finite() {
                Some(v.clamp(MIN_SPLIT_GRAPH_DETAIL, MAX_SPLIT_GRAPH_DETAIL).round())
            } else {
                None
            }
        });
        self.split_commit_detail = clamp_split(
            self.split_commit_detail,
            DEFAULT_SPLIT_COMMIT_DETAIL,
            MIN_SPLIT_COMMIT_DETAIL,
            MAX_SPLIT_COMMIT_DETAIL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shunt_core::RepoState;

    fn mk_repo(path: &str, name: &str) -> RepositoryInfo {
        RepositoryInfo {
            path: path.to_string(),
            name: name.to_string(),
            current_branch: Some("main".to_string()),
            head_commit_sha: None,
            is_detached: false,
            is_empty: false,
            repo_state: RepoState::Clean,
        }
    }

    fn temp_state_path(tag: &str) -> PathBuf {
        let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("shunt-gpui-test-{}-{tag}-{seq}", std::process::id()))
            .join("ui_state.json")
    }

    #[test]
    fn test_sanitize_clamps_and_dedups() {
        let mut repos = Vec::new();
        repos.push(mk_repo("   ", "empty"));
        repos.push(mk_repo("D:/Code/app", "app-first"));
        repos.push(mk_repo("D:\\Code\\app\\", "app-dup"));
        for i in 0..120 {
            repos.push(mk_repo(&format!("D:/Code/repo-{i}"), &format!("repo-{i}")));
        }

        let mut state = UiState {
            repositories: repos,
            workspace_root: Some("   ".to_string()),
            split_sidebar: 50.4,
            split_scm: 999.7,
            split_graph_detail: Some(120.2),
            split_commit_detail: f32::NAN,
            ..Default::default()
        };
        state.sanitize();

        assert_eq!(state.repositories.len(), MAX_REPOSITORIES);
        assert_eq!(state.repositories[0].name, "app-first");
        assert_eq!(state.workspace_root, None);
        assert_eq!(state.split_sidebar, MIN_SPLIT_SIDEBAR);
        assert_eq!(state.split_scm, MAX_SPLIT_SCM);
        assert_eq!(state.split_graph_detail, Some(MIN_SPLIT_GRAPH_DETAIL));
        assert_eq!(state.split_commit_detail, DEFAULT_SPLIT_COMMIT_DETAIL);
    }

    #[test]
    fn test_lenient_enum_deserialization() {
        let raw = r#"{
            "repositories": "not-an-array",
            "theme": "solarized",
            "file_view_mode": "grid",
            "diff_view_mode": "split",
            "sidebar_collapsed": "true",
            "split_sidebar": 310.6
        }"#;
        let mut state: UiState = serde_json::from_str(raw).unwrap();
        state.sanitize();

        assert!(state.repositories.is_empty());
        assert_eq!(state.theme, AppThemeMode::Dark);
        assert_eq!(state.file_view_mode, FileViewMode::Tree);
        assert_eq!(state.diff_view_mode, DiffViewMode::Split);
        assert!(!state.sidebar_collapsed);
        assert_eq!(state.split_sidebar, 311.0);
    }

    #[test]
    fn test_save_and_load_atomic_roundtrip() {
        let path = temp_state_path("roundtrip");
        let dir = path.parent().unwrap().to_path_buf();
        let state = UiState {
            repositories: vec![mk_repo("C:/repo/demo", "demo")],
            workspace_root: Some("C:/repo".to_string()),
            theme: AppThemeMode::Light,
            file_view_mode: FileViewMode::List,
            diff_view_mode: DiffViewMode::Split,
            sidebar_collapsed: true,
            split_sidebar: 280.4,
            split_scm: 360.0,
            split_graph_detail: Some(300.6),
            split_commit_detail: 400.0,
        };

        state.save_to(&path).unwrap();
        let loaded = UiState::load_from(&path);
        assert_eq!(loaded.repositories.len(), 1);
        assert_eq!(loaded.repositories[0].path, "C:/repo/demo");
        assert_eq!(loaded.workspace_root.as_deref(), Some("C:/repo"));
        assert_eq!(loaded.theme, AppThemeMode::Light);
        assert_eq!(loaded.file_view_mode, FileViewMode::List);
        assert_eq!(loaded.diff_view_mode, DiffViewMode::Split);
        assert!(loaded.sidebar_collapsed);
        assert_eq!(loaded.split_sidebar, 280.0);
        assert_eq!(loaded.split_graph_detail, Some(301.0));

        // 覆盖写后不应残留临时文件
        state.save_to(&path).unwrap();
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(entries.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_missing_and_corrupt_returns_default() {
        let path = temp_state_path("corrupt");
        let dir = path.parent().unwrap().to_path_buf();
        let missing = UiState::load_from(&path);
        assert_eq!(missing.theme, AppThemeMode::Dark);
        assert!(missing.repositories.is_empty());

        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "{ not valid json").unwrap();
        let corrupt = UiState::load_from(&path);
        assert_eq!(corrupt.theme, AppThemeMode::Dark);
        assert_eq!(corrupt.split_scm, DEFAULT_SPLIT_SCM);

        let _ = fs::remove_dir_all(&dir);
    }
}
