//! VS Code 风格源代码管理文件树引擎（1:1 翻译自 `src/utils/fileTree.ts`）
//!
//! 功能：
//! 1. Compact Folders（单子目录自动折叠压合，如 `src/components/CommitGraph`）
//! 2. 路径关键字实时过滤与空枝自动裁剪
//! 3. 目录在前、文件在后的自然数字序排序
//! 4. 递归叶节点路径提取（用于目录级暂存 / 取消暂存 / 放弃）
//! 5. 可见节点扁平化（供统一渲染与键盘上下导航）
//! 6. 目录级冲突/暂存/未跟踪汇总与 SCM 三分组去重

use shunt_core::{CommitChangedFile, FileDeltaStatus, FileStatusItem, RepoStatus};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// 任意可渲染在文件树中的最小文件条目契约（兼容 `FileStatusItem` 与 `CommitChangedFile`）
pub trait FileTreeItemInput: Clone {
    /// 文件相对路径（原始值，保留给后端命令使用）
    fn item_path(&self) -> &str;
    /// 旧文件路径（重命名/复制场景）
    fn item_old_path(&self) -> Option<&str> {
        None
    }
    /// 文件变更状态
    fn item_status(&self) -> FileDeltaStatus;
    /// 是否属于暂存区变动（仅工作区状态条目存在）
    fn item_is_staged(&self) -> Option<bool> {
        None
    }
    /// 新增行数（历史提交变更条目存在）
    fn item_additions(&self) -> Option<usize> {
        None
    }
    /// 删除行数（历史提交变更条目存在）
    fn item_deletions(&self) -> Option<usize> {
        None
    }
    /// 是否为二进制文件
    fn item_is_binary(&self) -> Option<bool> {
        None
    }
}

impl FileTreeItemInput for FileStatusItem {
    fn item_path(&self) -> &str {
        &self.path
    }

    fn item_old_path(&self) -> Option<&str> {
        self.old_path.as_deref()
    }

    fn item_status(&self) -> FileDeltaStatus {
        self.status
    }

    fn item_is_staged(&self) -> Option<bool> {
        Some(self.is_staged)
    }
}

impl FileTreeItemInput for CommitChangedFile {
    fn item_path(&self) -> &str {
        &self.path
    }

    fn item_old_path(&self) -> Option<&str> {
        self.old_path.as_deref()
    }

    fn item_status(&self) -> FileDeltaStatus {
        self.status
    }

    fn item_additions(&self) -> Option<usize> {
        Some(self.additions)
    }

    fn item_deletions(&self) -> Option<usize> {
        Some(self.deletions)
    }

    fn item_is_binary(&self) -> Option<bool> {
        Some(self.is_binary)
    }
}

/// 目录节点
#[derive(Debug, Clone)]
pub struct FileTreeDirNode<T: FileTreeItemInput> {
    /// 稳定唯一键（`dir:{full_path}`）
    pub id: String,
    /// 展示名（开启 Compact Folders 时为压合路径如 `src/components/CommitGraph`）
    pub name: String,
    /// 完整规范化目录路径（相对仓库根，不含首尾斜杠）
    pub full_path: String,
    /// 压合后的各段目录名称
    pub segments: Vec<String>,
    /// 子节点列表（目录在前、文件在后）
    pub children: Vec<FileTreeNode<T>>,
    /// 递归包含的文件总数
    pub file_count: usize,
    /// 递归包含的全部文件原始 `path`
    pub leaf_paths: Vec<String>,
    /// 树层级深度（根层为 0）
    pub depth: usize,
}

/// 文件节点
#[derive(Debug, Clone)]
pub struct FileTreeFileNode<T: FileTreeItemInput> {
    /// 稳定唯一键（`file:{path}:{1|0}`）
    pub id: String,
    /// 文件名（不含目录）
    pub name: String,
    /// 父目录路径
    pub dir_path: String,
    /// 原始文件路径
    pub full_path: String,
    /// 原始业务数据项
    pub item: T,
    /// 树层级深度（根层为 0）
    pub depth: usize,
}

/// 文件树统一节点枚举
#[derive(Debug, Clone)]
pub enum FileTreeNode<T: FileTreeItemInput> {
    Dir(FileTreeDirNode<T>),
    File(FileTreeFileNode<T>),
}

impl<T: FileTreeItemInput> FileTreeNode<T> {
    /// 返回节点稳定唯一键
    pub fn id(&self) -> &str {
        match self {
            Self::Dir(d) => &d.id,
            Self::File(f) => &f.id,
        }
    }

    /// 返回节点展示名称
    pub fn name(&self) -> &str {
        match self {
            Self::Dir(d) => &d.name,
            Self::File(f) => &f.name,
        }
    }

    /// 返回节点深度
    pub fn depth(&self) -> usize {
        match self {
            Self::Dir(d) => d.depth,
            Self::File(f) => f.depth,
        }
    }
}

/// 文件树构建参数
#[derive(Debug, Clone)]
pub struct BuildFileTreeOptions {
    /// 是否开启 VS Code Compact Folders 自动压合单子目录（默认 `true`）
    pub compact_folders: bool,
    /// 路径/文件名搜索过滤关键字（大小写不敏感）
    pub filter: Option<String>,
}

impl Default for BuildFileTreeOptions {
    fn default() -> Self {
        Self {
            compact_folders: true,
            filter: None,
        }
    }
}

/// 文件路径拆解结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePathParts {
    /// 文件名（含扩展名）
    pub file_name: String,
    /// 父目录路径（无目录时为空串）
    pub dir_path: String,
    /// 小写扩展名（不含 `.`，点文件如 `.gitignore` 为空串）
    pub ext: String,
}

/// 目录级变更状态汇总（供目录徽标/批量操作提示复用）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirStatusSummary {
    pub total: usize,
    pub conflicted: usize,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub renamed: usize,
    pub copied: usize,
}

/// SCM 三分组去重结果（严格对齐 VS Code 与 `StatusPanel.tsx`）
#[derive(Debug, Clone, Default)]
pub struct ScmGroupedItems {
    /// 合并冲突分组（统一标准化 `status = Conflicted, is_staged = false`）
    pub conflicts: Vec<FileStatusItem>,
    /// 暂存的更改分组
    pub staged: Vec<FileStatusItem>,
    /// 更改分组（合并非冲突 `unstaged` 与 `untracked`，按路径去重）
    pub changes: Vec<FileStatusItem>,
}

/// 内部构树可变中间节点
struct MutableDir<T: FileTreeItemInput> {
    name: String,
    full_path: String,
    dirs: HashMap<String, MutableDir<T>>,
    files: Vec<FileTreeFileNode<T>>,
}

/// 比较两个纯 ASCII 数字片段的数值大小（避免大数溢出）
fn compare_numeric_runs(a: &str, b: &str) -> Ordering {
    let a_trim = a.trim_start_matches('0');
    let b_trim = b.trim_start_matches('0');
    let len_ord = a_trim.len().cmp(&b_trim.len());
    if len_ord != Ordering::Equal {
        return len_ord;
    }
    let val_ord = a_trim.cmp(b_trim);
    if val_ord != Ordering::Equal {
        return val_ord;
    }
    // 数值相等时，按前导零长度确定次序
    a.len().cmp(&b.len())
}

/// 忽略大小写的自然数字序比较器（如 `item2.ts < item10.ts`）
pub fn natural_compare(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    let mut a_buf = String::new();
    let mut b_buf = String::new();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    a_buf.clear();
                    b_buf.clear();
                    while let Some(&c) = ai.peek() {
                        if c.is_ascii_digit() {
                            a_buf.push(c);
                            ai.next();
                        } else {
                            break;
                        }
                    }
                    while let Some(&c) = bi.peek() {
                        if c.is_ascii_digit() {
                            b_buf.push(c);
                            bi.next();
                        } else {
                            break;
                        }
                    }
                    let ord = compare_numeric_runs(&a_buf, &b_buf);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    ai.next();
                    bi.next();
                    let ord = ac.to_lowercase().cmp(bc.to_lowercase());
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
            }
        }
    }
}

/// 规范化路径分隔符，去除冗余前缀 `./` 或首尾斜杠
pub fn normalize_tree_path(raw_path: &str) -> String {
    let replaced = raw_path.replace('\\', "/");
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.trim_start_matches('/');
    }
    s.trim_matches('/').to_string()
}

/// 拆解文件路径为文件名、目录路径与小写扩展名
pub fn split_file_path(raw_path: &str) -> FilePathParts {
    let normalized = normalize_tree_path(raw_path);
    let (dir_path, file_name) = match normalized.rfind('/') {
        Some(idx) => (
            normalized[..idx].to_string(),
            normalized[idx + 1..].to_string(),
        ),
        None => (String::new(), normalized),
    };
    let ext = match file_name.rfind('.') {
        Some(dot_idx) if dot_idx > 0 => file_name[dot_idx + 1..].to_ascii_lowercase(),
        _ => String::new(),
    };
    FilePathParts {
        file_name,
        dir_path,
        ext,
    }
}

/// 过滤文件列表（用于 List 视图或 Tree 构树前预筛选）
pub fn filter_file_items<T: FileTreeItemInput>(items: &[T], filter: Option<&str>) -> Vec<T> {
    let keyword = match filter {
        Some(raw) => {
            let trimmed = raw.trim().to_lowercase();
            if trimmed.is_empty() {
                return items.to_vec();
            }
            trimmed
        }
        None => return items.to_vec(),
    };

    items
        .iter()
        .filter(|item| {
            if item.item_path().to_lowercase().contains(&keyword) {
                return true;
            }
            if let Some(old_path) = item.item_old_path()
                && old_path.to_lowercase().contains(&keyword)
            {
                return true;
            }
            false
        })
        .cloned()
        .collect()
}

/// 递归定型可变目录节点（执行可选的 Compact Folders 单子目录压合与自然排序）
fn finalize_dir<T: FileTreeItemInput>(
    dir: MutableDir<T>,
    depth: usize,
    compact_folders: bool,
) -> FileTreeDirNode<T> {
    let mut compacted_segments = vec![dir.name.clone()];
    let mut current = dir;

    if compact_folders {
        while current.files.is_empty() && current.dirs.len() == 1 {
            let only_key = match current.dirs.keys().next() {
                Some(k) => k.clone(),
                None => break,
            };
            let only_child = match current.dirs.remove(&only_key) {
                Some(child) => child,
                None => break,
            };
            compacted_segments.push(only_child.name.clone());
            current = only_child;
        }
    }

    let mut sub_dirs: Vec<MutableDir<T>> = current.dirs.into_values().collect();
    sub_dirs.sort_by(|a, b| natural_compare(&a.name, &b.name));
    let child_dirs: Vec<FileTreeDirNode<T>> = sub_dirs
        .into_iter()
        .map(|sub| finalize_dir(sub, depth + 1, compact_folders))
        .collect();

    let mut child_files = current.files;
    child_files.sort_by(|a, b| natural_compare(&a.name, &b.name));
    for file_node in &mut child_files {
        file_node.depth = depth + 1;
    }

    let mut leaf_paths = Vec::new();
    for sub_dir in &child_dirs {
        leaf_paths.extend(sub_dir.leaf_paths.iter().cloned());
    }
    for file_node in &child_files {
        leaf_paths.push(file_node.full_path.clone());
    }

    let mut children = Vec::with_capacity(child_dirs.len() + child_files.len());
    for sub_dir in child_dirs {
        children.push(FileTreeNode::Dir(sub_dir));
    }
    for file_node in child_files {
        children.push(FileTreeNode::File(file_node));
    }

    let file_count = leaf_paths.len();
    let full_path = current.full_path;
    FileTreeDirNode {
        id: format!("dir:{full_path}"),
        name: compacted_segments.join("/"),
        full_path,
        segments: compacted_segments,
        children,
        file_count,
        leaf_paths,
        depth,
    }
}

/// 将扁平文件列表构建为 VS Code 风格目录树（可选 Compact Folders 单子目录压合）
pub fn build_file_tree<T: FileTreeItemInput>(
    items: &[T],
    options: &BuildFileTreeOptions,
) -> Vec<FileTreeNode<T>> {
    let filtered = filter_file_items(items, options.filter.as_deref());
    if filtered.is_empty() {
        return Vec::new();
    }

    let mut root = MutableDir {
        name: String::new(),
        full_path: String::new(),
        dirs: HashMap::new(),
        files: Vec::new(),
    };

    for item in filtered {
        let normalized = normalize_tree_path(item.item_path());
        let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            continue;
        }

        let mut cursor = &mut root;
        let mut dir_parts: Vec<&str> = Vec::with_capacity(segments.len().saturating_sub(1));

        for &seg in &segments[..segments.len() - 1] {
            dir_parts.push(seg);
            let full_path = dir_parts.join("/");
            cursor = cursor.dirs.entry(seg.to_string()).or_insert_with(|| MutableDir {
                name: seg.to_string(),
                full_path,
                dirs: HashMap::new(),
                files: Vec::new(),
            });
        }

        let file_name = segments[segments.len() - 1].to_string();
        let dir_path = dir_parts.join("/");
        let raw_path = item.item_path().to_string();
        let staged_flag = if item.item_is_staged().unwrap_or(false) {
            "1"
        } else {
            "0"
        };

        cursor.files.push(FileTreeFileNode {
            id: format!("file:{raw_path}:{staged_flag}"),
            name: file_name,
            dir_path,
            full_path: raw_path,
            item,
            depth: 0, // 定型阶段写入真实压合后深度
        });
    }

    let mut top_dirs_raw: Vec<MutableDir<T>> = root.dirs.into_values().collect();
    top_dirs_raw.sort_by(|a, b| natural_compare(&a.name, &b.name));
    let top_dirs = top_dirs_raw
        .into_iter()
        .map(|sub| FileTreeNode::Dir(finalize_dir(sub, 0, options.compact_folders)));

    let mut top_files = root.files;
    top_files.sort_by(|a, b| natural_compare(&a.name, &b.name));
    for file_node in &mut top_files {
        file_node.depth = 0;
    }

    let mut result = Vec::new();
    result.extend(top_dirs);
    result.extend(top_files.into_iter().map(FileTreeNode::File));
    result
}

/// 递归收集树中所有目录节点 ID（供“全部折叠”功能使用）
pub fn collect_all_dir_ids<T: FileTreeItemInput>(nodes: &[FileTreeNode<T>]) -> Vec<String> {
    fn walk<T: FileTreeItemInput>(list: &[FileTreeNode<T>], ids: &mut Vec<String>) {
        for node in list {
            if let FileTreeNode::Dir(dir) = node {
                ids.push(dir.id.clone());
                walk(&dir.children, ids);
            }
        }
    }
    let mut ids = Vec::new();
    walk(nodes, &mut ids);
    ids
}

/// 提取目录节点下所有递归文件的原始路径（供目录级暂存/放弃）
pub fn collect_descendant_paths<T: FileTreeItemInput>(dir: &FileTreeDirNode<T>) -> Vec<String> {
    dir.leaf_paths.clone()
}

/// 按当前折叠集合先序打平可见节点引用（零子树拷贝，供虚拟列表与键盘导航复用）
pub fn flatten_visible_tree<'a, T: FileTreeItemInput>(
    nodes: &'a [FileTreeNode<T>],
    collapsed_dirs: &HashSet<String>,
) -> Vec<&'a FileTreeNode<T>> {
    fn walk<'a, T: FileTreeItemInput>(
        list: &'a [FileTreeNode<T>],
        collapsed_dirs: &HashSet<String>,
        out: &mut Vec<&'a FileTreeNode<T>>,
    ) {
        for node in list {
            out.push(node);
            if let FileTreeNode::Dir(dir) = node
                && !collapsed_dirs.contains(&dir.id)
            {
                walk(&dir.children, collapsed_dirs, out);
            }
        }
    }
    let mut result = Vec::new();
    walk(nodes, collapsed_dirs, &mut result);
    result
}

/// 递归汇总目录下冲突、暂存、未暂存与未跟踪数量
pub fn summarize_dir_status<T: FileTreeItemInput>(dir: &FileTreeDirNode<T>) -> DirStatusSummary {
    fn walk<T: FileTreeItemInput>(nodes: &[FileTreeNode<T>], acc: &mut DirStatusSummary) {
        for node in nodes {
            match node {
                FileTreeNode::Dir(sub) => walk(&sub.children, acc),
                FileTreeNode::File(file) => {
                    acc.total += 1;
                    let status = file.item.item_status();
                    let is_staged = file.item.item_is_staged().unwrap_or(false);
                    match status {
                        FileDeltaStatus::Conflicted => acc.conflicted += 1,
                        FileDeltaStatus::Untracked => acc.untracked += 1,
                        FileDeltaStatus::Added => acc.added += 1,
                        FileDeltaStatus::Modified => acc.modified += 1,
                        FileDeltaStatus::Deleted => acc.deleted += 1,
                        FileDeltaStatus::Renamed => acc.renamed += 1,
                        FileDeltaStatus::Copied => acc.copied += 1,
                    }
                    if status != FileDeltaStatus::Conflicted && status != FileDeltaStatus::Untracked
                    {
                        if is_staged {
                            acc.staged += 1;
                        } else {
                            acc.unstaged += 1;
                        }
                    }
                }
            }
        }
    }
    let mut summary = DirStatusSummary::default();
    walk(&dir.children, &mut summary);
    summary
}

/// 按规格书 3.4 的严格去重规则把 `RepoStatus` 划分为「合并冲突」「暂存的更改」「更改」三组
pub fn group_status_items(status: &RepoStatus) -> ScmGroupedItems {
    let mut conflict_paths = HashSet::new();
    let mut conflicts = Vec::new();

    for item in &status.conflicted {
        if conflict_paths.insert(item.path.clone()) {
            conflicts.push(FileStatusItem {
                path: item.path.clone(),
                old_path: item.old_path.clone(),
                status: FileDeltaStatus::Conflicted,
                is_staged: false,
            });
        }
    }
    for item in &status.unstaged {
        if item.status == FileDeltaStatus::Conflicted && conflict_paths.insert(item.path.clone()) {
            conflicts.push(FileStatusItem {
                path: item.path.clone(),
                old_path: item.old_path.clone(),
                status: FileDeltaStatus::Conflicted,
                is_staged: false,
            });
        }
    }

    let staged = status.staged.clone();

    let mut seen_changes = HashSet::new();
    let mut changes = Vec::new();
    for item in &status.unstaged {
        if item.status != FileDeltaStatus::Conflicted
            && !conflict_paths.contains(&item.path)
            && seen_changes.insert(item.path.clone())
        {
            changes.push(item.clone());
        }
    }
    for item in &status.untracked {
        if !conflict_paths.contains(&item.path) && seen_changes.insert(item.path.clone()) {
            changes.push(item.clone());
        }
    }

    ScmGroupedItems {
        conflicts,
        staged,
        changes,
    }
}

/// 生成跨分组唯一文件键，避免同一文件同时在暂存区和工作区时选中态串行
pub fn scm_item_key(item: &FileStatusItem) -> String {
    let bucket = if item.status == FileDeltaStatus::Conflicted {
        "conflict"
    } else if item.is_staged {
        "staged"
    } else {
        "changes"
    };
    format!("{bucket}:{}", item.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_item(path: &str, status: FileDeltaStatus, is_staged: bool) -> FileStatusItem {
        FileStatusItem {
            path: path.to_string(),
            old_path: None,
            status,
            is_staged,
        }
    }

    #[test]
    fn test_normalize_and_split_path() {
        assert_eq!(normalize_tree_path(r".\src\lib\mod.rs"), "src/lib/mod.rs");
        assert_eq!(normalize_tree_path(r".\src\\lib\mod.rs"), "src//lib/mod.rs");
        assert_eq!(normalize_tree_path("././src/main.rs/"), "src/main.rs");
        assert_eq!(normalize_tree_path("/a/b/c/"), "a/b/c");

        let parts = split_file_path(r".\src\components\Header.TSX");
        assert_eq!(parts.dir_path, "src/components");
        assert_eq!(parts.file_name, "Header.TSX");
        assert_eq!(parts.ext, "tsx");

        let dotfile = split_file_path(".gitignore");
        assert_eq!(dotfile.dir_path, "");
        assert_eq!(dotfile.file_name, ".gitignore");
        assert_eq!(dotfile.ext, "");
    }

    #[test]
    fn test_natural_compare() {
        assert_eq!(natural_compare("item2.ts", "item10.ts"), Ordering::Less);
        assert_eq!(natural_compare("File1.rs", "file2.rs"), Ordering::Less);
        assert_eq!(natural_compare("alpha", "alpha"), Ordering::Equal);
    }

    #[test]
    fn test_compact_folders_and_ordering() {
        let items = vec![
            status_item("zeta.rs", FileDeltaStatus::Modified, false),
            status_item("src/components/CommitGraph/Graph.tsx", FileDeltaStatus::Modified, false),
            status_item("src/components/CommitGraph/Detail.tsx", FileDeltaStatus::Added, true),
            status_item("src/components/item10.ts", FileDeltaStatus::Untracked, false),
            status_item("src/components/item2.ts", FileDeltaStatus::Untracked, false),
        ];

        let tree = build_file_tree(&items, &BuildFileTreeOptions::default());
        assert_eq!(tree.len(), 2);

        // 目录永远排在文件之前
        let FileTreeNode::Dir(root_dir) = &tree[0] else {
            panic!("首节点应为目录");
        };
        assert_eq!(root_dir.name, "src/components");
        assert_eq!(root_dir.full_path, "src/components");
        assert_eq!(root_dir.segments, vec!["src", "components"]);
        assert_eq!(root_dir.depth, 0);
        assert_eq!(root_dir.file_count, 4);
        assert_eq!(root_dir.children.len(), 3);

        // 子目录 CommitGraph 排在 item2.ts 与 item10.ts 之前
        let FileTreeNode::Dir(sub_dir) = &root_dir.children[0] else {
            panic!("应为 CommitGraph 子目录");
        };
        assert_eq!(sub_dir.name, "CommitGraph");
        assert_eq!(sub_dir.depth, 1);
        assert_eq!(sub_dir.file_count, 2);
        assert_eq!(root_dir.children[1].name(), "item2.ts");
        assert_eq!(root_dir.children[2].name(), "item10.ts");

        // 目录汇总验证
        let summary = summarize_dir_status(root_dir);
        assert_eq!(summary.total, 4);
        assert_eq!(summary.staged, 1);
        assert_eq!(summary.unstaged, 1);
        assert_eq!(summary.untracked, 2);
        assert_eq!(summary.added, 1);
        assert_eq!(summary.modified, 1);

        // 折叠与收集
        let all_ids = collect_all_dir_ids(&tree);
        assert_eq!(all_ids, vec!["dir:src/components", "dir:src/components/CommitGraph"]);

        let mut collapsed = HashSet::new();
        collapsed.insert("dir:src/components".to_string());
        let visible = flatten_visible_tree(&tree, &collapsed);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].id(), "dir:src/components");
        assert_eq!(visible[1].name(), "zeta.rs");
    }

    #[test]
    fn test_filter_matches_old_path_and_non_compact() {
        let mut renamed = status_item("new/name.rs", FileDeltaStatus::Renamed, true);
        renamed.old_path = Some("legacy/old_file.rs".to_string());
        let items = vec![renamed, status_item("a/b/c.rs", FileDeltaStatus::Modified, false)];

        let filtered = filter_file_items(&items, Some("OLD_FILE"));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].path, "new/name.rs");

        let opts = BuildFileTreeOptions {
            compact_folders: false,
            filter: None,
        };
        let tree = build_file_tree(&items[1..], &opts);
        let FileTreeNode::Dir(a) = &tree[0] else {
            panic!("应为目录 a");
        };
        assert_eq!(a.name, "a");
        let FileTreeNode::Dir(b) = &a.children[0] else {
            panic!("非压合模式下应逐层展开");
        };
        assert_eq!(b.name, "b");
    }

    #[test]
    fn test_group_status_items_dedup() {
        let status = RepoStatus {
            staged: vec![status_item("a.rs", FileDeltaStatus::Modified, true)],
            unstaged: vec![
                status_item("conflict.rs", FileDeltaStatus::Conflicted, false),
                status_item("a.rs", FileDeltaStatus::Modified, false),
                status_item("dup.rs", FileDeltaStatus::Modified, false),
            ],
            untracked: vec![
                status_item("conflict.rs", FileDeltaStatus::Untracked, false),
                status_item("dup.rs", FileDeltaStatus::Untracked, false),
                status_item("new.rs", FileDeltaStatus::Untracked, false),
            ],
            conflicted: vec![status_item("conflict.rs", FileDeltaStatus::Conflicted, true)],
            is_clean: false,
            has_conflicts: true,
        };

        let grouped = group_status_items(&status);
        assert_eq!(grouped.conflicts.len(), 1);
        assert!(!grouped.conflicts[0].is_staged);
        assert_eq!(grouped.staged.len(), 1);
        let change_paths: Vec<&str> = grouped.changes.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(change_paths, vec!["a.rs", "dup.rs", "new.rs"]);
    }
}
