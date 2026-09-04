/**
 * Tauri IPC 统一调用与降级 Mock API 服务层
 * 封装后端 12 个核心 Git IPC 接口并实现浏览器独立预览 fallback
 */

import { invoke } from '@tauri-apps/api/core';
import type {
  RepositoryInfo,
  BranchList,
  RepoStatus,
  FileDiff,
  CommitNode,
  CommitHistoryPage,
  CommitDetail,
  GitError,
} from '../types/git';

/**
 * 判断当前是否处于 Tauri 桌面宿主环境
 */
export function isTauriEnvironment(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * 内部模拟状态仓库（用于普通浏览器预览测试，模拟真实 Git 状态机）
 */
let mockCurrentBranch = 'main';
let mockRepoPath = 'c:/CodeProject/RustProject/my-git';

let mockStatus: RepoStatus = {
  staged: [
    {
      path: 'src/components/CommitGraph/CanvasGraph.tsx',
      status: 'MODIFIED',
      is_staged: true,
    },
    {
      path: 'src/types/git.ts',
      status: 'ADDED',
      is_staged: true,
    },
  ],
  unstaged: [
    {
      path: 'src/store/useGitStore.ts',
      status: 'MODIFIED',
      is_staged: false,
    },
    {
      path: 'src-tauri/src/git/graph_builder.rs',
      status: 'MODIFIED',
      is_staged: false,
    },
  ],
  untracked: [
    {
      path: 'docs/architecture/graph_rendering.md',
      status: 'UNTRACKED',
      is_staged: false,
    },
    {
      path: 'tests/fixtures/sample_diff.patch',
      status: 'UNTRACKED',
      is_staged: false,
    },
  ],
  is_clean: false,
  has_conflicts: false,
};

let mockCommits: CommitNode[] = [
  {
    sha: '9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b',
    short_sha: '9a8b7c6',
    summary: 'feat(graph): 实现 60fps Canvas 贝塞尔曲线分支渲染与虚拟滚动',
    message:
      'feat(graph): 实现 60fps Canvas 贝塞尔曲线分支渲染与虚拟滚动\n\n- 引入 @tanstack/react-virtual 实现视口裁剪\n- 支持多车道 (Lanes) 独立贝塞尔汇聚与分叉连线\n- 适配 DevicePixelRatio 高分屏防模糊',
    author_name: 'Rust Dev',
    author_email: 'dev@mygit.com',
    timestamp: Math.floor(Date.now() / 1000) - 300,
    parent_shas: ['8f7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b'],
    lane: 0,
    connections: [
      {
        parent_sha: '8f7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b',
        from_lane: 0,
        to_lane: 0,
      },
    ],
    refs: [
      { name: 'main', is_head: true, is_remote: false, is_tag: false },
      { name: 'origin/main', is_head: false, is_remote: true, is_tag: false },
      { name: 'v0.2.0', is_head: false, is_remote: false, is_tag: true },
    ],
  },
  {
    sha: '8f7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b',
    short_sha: '8f7e6d5',
    summary: 'merge: 合并分支 feature/diff-viewer 到 main',
    message: 'merge: 合并分支 feature/diff-viewer 到 main',
    author_name: 'Reviewer',
    author_email: 'reviewer@mygit.com',
    timestamp: Math.floor(Date.now() / 1000) - 3600,
    parent_shas: [
      '7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c',
      '6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d',
    ],
    lane: 0,
    connections: [
      {
        parent_sha: '7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c',
        from_lane: 0,
        to_lane: 0,
      },
      {
        parent_sha: '6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d',
        from_lane: 0,
        to_lane: 1,
      },
    ],
    refs: [],
  },
  {
    sha: '6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d',
    short_sha: '6d5c4b3',
    summary: 'feat(diff): 完成双行号与行增删高亮视图',
    message: 'feat(diff): 完成双行号与行增删高亮视图',
    author_name: 'Frontend Lead',
    author_email: 'fe@mygit.com',
    timestamp: Math.floor(Date.now() / 1000) - 7200,
    parent_shas: ['5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e'],
    lane: 1,
    connections: [
      {
        parent_sha: '5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e',
        from_lane: 1,
        to_lane: 0,
      },
    ],
    refs: [{ name: 'feature/diff-viewer', is_head: false, is_remote: false, is_tag: false }],
  },
  {
    sha: '7e6d5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c',
    short_sha: '7e6d5c4',
    summary: 'feat(status): 优化 Staged 与 Unstaged 状态提取算法',
    message: 'feat(status): 优化 Staged 与 Unstaged 状态提取算法',
    author_name: 'Rust Dev',
    author_email: 'dev@mygit.com',
    timestamp: Math.floor(Date.now() / 1000) - 10800,
    parent_shas: ['5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e'],
    lane: 0,
    connections: [
      {
        parent_sha: '5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e',
        from_lane: 0,
        to_lane: 0,
      },
    ],
    refs: [],
  },
  {
    sha: '5c4b3a2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e',
    short_sha: '5c4b3a2',
    summary: 'chore: 初始化项目结构并配置 Tauri v2 与 React 19',
    message: 'chore: 初始化项目结构并配置 Tauri v2 与 React 19',
    author_name: 'System',
    author_email: 'admin@mygit.com',
    timestamp: Math.floor(Date.now() / 1000) - 86400,
    parent_shas: [],
    lane: 0,
    connections: [],
    refs: [{ name: 'v0.1.0', is_head: false, is_remote: false, is_tag: true }],
  },
];

/**
 * 包装 IPC 调用，在异常时友好解析
 */
async function callIpc<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!isTauriEnvironment()) {
    throw new Error('NOT_IN_TAURI');
  }
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    if (typeof err === 'object' && err !== null && 'code' in err) {
      throw err as GitError;
    }
    throw {
      code: 'UNKNOWN',
      message: typeof err === 'string' ? err : '调用底层 Git 接口失败',
      details: JSON.stringify(err),
    } as GitError;
  }
}

/**
 * 0. 原生目录选择（Tauri dialog 插件）+ 工作区扫描
 */
export async function pickDirectory(title = '选择文件夹'): Promise<string | null> {
  if (!isTauriEnvironment()) return null;
  try {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const selected = await open({ directory: true, multiple: false, title });
    if (!selected) return null;
    return Array.isArray(selected) ? selected[0] ?? null : (selected as string);
  } catch {
    return null;
  }
}

export async function scanRepositories(
  rootPath: string,
  maxDepth = 3
): Promise<RepositoryInfo[]> {
  if (isTauriEnvironment()) {
    return await callIpc<RepositoryInfo[]>('scan_repositories', {
      root_path: rootPath,
      max_depth: maxDepth,
    });
  }

  // 浏览器预览 Mock：基于根目录名派生 3 个示例仓库
  const base = rootPath.replace(/[/\\]+$/, '');
  const leaf = base.split(/[/\\]/).filter(Boolean).pop() || 'workspace';
  return ['my-git', 'demo-app', 'notes'].map((name, i) => ({
    path: `${base}/${name}`,
    name: i === 0 ? leaf : name,
    current_branch: 'main',
    head_commit_sha: mockCommits[0]?.sha || null,
    is_detached: false,
    is_empty: false,
  }));
}

/**
 * 1. 打开并验证指定路径的本地 Git 仓库
 */
export async function openRepository(path: string): Promise<RepositoryInfo> {
  if (isTauriEnvironment()) {
    return await callIpc<RepositoryInfo>('open_repository', { repo_path: path });
  }

  mockRepoPath = path;
  const name = path.split(/[/\\]/).filter(Boolean).pop() || 'my-git';
  return {
    path,
    name,
    current_branch: mockCurrentBranch,
    head_commit_sha: mockCommits[0]?.sha || null,
    is_detached: false,
    is_empty: false,
  };
}

/**
 * 2. 获取仓库当前所有本地分支与远程分支
 */
export async function getBranches(repoPath: string): Promise<BranchList> {
  if (isTauriEnvironment()) {
    return await callIpc<BranchList>('get_branches', { repo_path: repoPath });
  }

  return {
    current_branch: mockCurrentBranch,
    local_branches: ['main', 'feature/diff-viewer', 'feature/canvas-graph', 'develop'],
    remote_branches: ['origin/main', 'origin/develop', 'origin/HEAD'],
  };
}

/**
 * 3. 获取工作区与暂存区完整状态
 */
export async function getStatus(repoPath: string): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('get_status', { repo_path: repoPath });
  }

  return { ...mockStatus };
}

/**
 * 4. 暂存指定路径文件
 */
export async function stageFiles(repoPath: string, paths: string[]): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('stage_files', { repo_path: repoPath, paths });
  }

  const toStage = [...mockStatus.unstaged, ...mockStatus.untracked].filter((item) =>
    paths.includes(item.path)
  );
  mockStatus.staged = [
    ...mockStatus.staged,
    ...toStage.map((i) => ({ ...i, is_staged: true, status: (i.status === 'UNTRACKED' ? 'ADDED' : i.status) as any })),
  ];
  mockStatus.unstaged = mockStatus.unstaged.filter((i) => !paths.includes(i.path));
  mockStatus.untracked = mockStatus.untracked.filter((i) => !paths.includes(i.path));
  mockStatus.is_clean =
    mockStatus.staged.length === 0 &&
    mockStatus.unstaged.length === 0 &&
    mockStatus.untracked.length === 0;
  return { ...mockStatus };
}

/**
 * 5. 取消暂存指定路径文件
 */
export async function unstageFiles(repoPath: string, paths: string[]): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('unstage_files', { repo_path: repoPath, paths });
  }

  const toUnstage = mockStatus.staged.filter((item) => paths.includes(item.path));
  mockStatus.staged = mockStatus.staged.filter((i) => !paths.includes(i.path));
  mockStatus.unstaged = [
    ...mockStatus.unstaged,
    ...toUnstage.map((i) => ({ ...i, is_staged: false })),
  ];
  mockStatus.is_clean =
    mockStatus.staged.length === 0 &&
    mockStatus.unstaged.length === 0 &&
    mockStatus.untracked.length === 0;
  return { ...mockStatus };
}

/**
 * 6. 暂存工作区所有变动及未跟踪文件
 */
export async function stageAll(repoPath: string): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('stage_all', { repo_path: repoPath });
  }

  const all = [
    ...mockStatus.unstaged.map((i) => ({ ...i, is_staged: true })),
    ...mockStatus.untracked.map((i) => ({ ...i, is_staged: true, status: 'ADDED' as const })),
  ];
  mockStatus.staged = [...mockStatus.staged, ...all];
  mockStatus.unstaged = [];
  mockStatus.untracked = [];
  return { ...mockStatus };
}

/**
 * 7. 撤销暂存区中所有暂存条目
 */
export async function unstageAll(repoPath: string): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('unstage_all', { repo_path: repoPath });
  }

  const unstaged = mockStatus.staged.map((i) => ({ ...i, is_staged: false }));
  mockStatus.unstaged = [...mockStatus.unstaged, ...unstaged];
  mockStatus.staged = [];
  return { ...mockStatus };
}

/**
 * 8. 丢弃工作区更改（单文件或批量）
 */
export async function discardChanges(repoPath: string, paths: string[]): Promise<RepoStatus> {
  if (isTauriEnvironment()) {
    return await callIpc<RepoStatus>('discard_changes', { repo_path: repoPath, paths });
  }

  mockStatus.unstaged = mockStatus.unstaged.filter((i) => !paths.includes(i.path));
  mockStatus.untracked = mockStatus.untracked.filter((i) => !paths.includes(i.path));
  mockStatus.is_clean =
    mockStatus.staged.length === 0 &&
    mockStatus.unstaged.length === 0 &&
    mockStatus.untracked.length === 0;
  return { ...mockStatus };
}

/**
 * 9. 获取特定文件的 Unified Diff 对比
 */
export async function getFileDiff(
  repoPath: string,
  filePath: string,
  staged: boolean
): Promise<FileDiff> {
  if (isTauriEnvironment()) {
    return await callIpc<FileDiff>('get_file_diff', {
      repo_path: repoPath,
      file_path: filePath,
      staged,
    });
  }

  // 降级生成逼真的 Unified Diff 结构
  return {
      file_path: filePath,
      old_file_path: null,
      is_binary: filePath.endsWith('.png') || filePath.endsWith('.zip'),
      additions: 14,
      deletions: 3,
      hunks: [
        {
          header: '@@ -18,7 +18,18 @@ export function renderVisibleGraph(',
          old_start: 18,
          old_lines: 7,
          new_start: 18,
          new_lines: 18,
          lines: [
            {
              line_type: 'CONTEXT',
              old_lineno: 18,
              new_lineno: 18,
              content: '  ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);',
            },
            {
              line_type: 'DELETION',
              old_lineno: 19,
              new_lineno: null,
              content: '  // 旧的线宽为 1px，高分屏显得单薄',
            },
            {
              line_type: 'DELETION',
              old_lineno: 20,
              new_lineno: null,
              content: '  ctx.lineWidth = 1;',
            },
            {
              line_type: 'ADDITION',
              old_lineno: null,
              new_lineno: 19,
              content: '  // 使用适应高 DPI 屏的平滑线宽 2px 与圆润线帽',
            },
            {
              line_type: 'ADDITION',
              old_lineno: null,
              new_lineno: 20,
              content: '  ctx.lineWidth = GRAPH_CONFIG.LINE_WIDTH;',
            },
            {
              line_type: 'ADDITION',
              old_lineno: null,
              new_lineno: 21,
              content: "  ctx.lineCap = 'round';",
            },
            {
              line_type: 'CONTEXT',
              old_lineno: 21,
              new_lineno: 22,
              content: '  const renderStart = Math.max(0, startIndex - 2);',
            },
            {
              line_type: 'CONTEXT',
              old_lineno: 22,
              new_lineno: 23,
              content: '  const renderEnd = Math.min(commits.length - 1, endIndex + 2);',
            },
          ],
        },
      ],
    };
}

/**
 * 10. 执行原子提交操作
 */
export async function commit(
  repoPath: string,
  message: string,
  authorName?: string,
  authorEmail?: string
): Promise<CommitNode> {
  if (isTauriEnvironment()) {
    return await callIpc<CommitNode>('commit', {
      repo_path: repoPath,
      message,
      author_name: authorName,
      author_email: authorEmail,
    });
  }

  const summary = message.split('\n')[0].trim();
  const shortSha = Math.random().toString(16).substring(2, 9);
  const fullSha = shortSha + '000000000000000000000000000000000';
  const newCommit: CommitNode = {
    sha: fullSha,
    short_sha: shortSha,
    summary,
    message,
    author_name: authorName || 'Rust Dev',
    author_email: authorEmail || 'dev@mygit.com',
    timestamp: Math.floor(Date.now() / 1000),
    parent_shas: mockCommits.length > 0 ? [mockCommits[0].sha] : [],
    lane: 0,
    connections:
      mockCommits.length > 0
        ? [
            {
              parent_sha: mockCommits[0].sha,
              from_lane: 0,
              to_lane: mockCommits[0].lane,
            },
          ]
        : [],
    refs: [{ name: mockCurrentBranch, is_head: true, is_remote: false, is_tag: false }],
  };

  // 转移旧 commit 的 HEAD 标记
  if (mockCommits.length > 0) {
    mockCommits[0].refs = mockCommits[0].refs.map((r) =>
      r.name === mockCurrentBranch ? { ...r, is_head: false } : r
    );
  }
  mockCommits.unshift(newCommit);
  // 暂存区清空
  mockStatus.staged = [];
  mockStatus.is_clean =
    mockStatus.unstaged.length === 0 && mockStatus.untracked.length === 0;

  return newCommit;
}

/**
 * 11. 分页获取提交历史与分支拓扑
 */
export async function getCommitHistory(
  repoPath: string,
  limit: number = 100,
  offset: number = 0
): Promise<CommitHistoryPage> {
  if (isTauriEnvironment()) {
    return await callIpc<CommitHistoryPage>('get_commit_history', {
      repo_path: repoPath,
      limit,
      offset,
    });
  }

  const slice = mockCommits.slice(offset, offset + limit);
  return {
    commits: slice,
    total: mockCommits.length,
    offset,
    limit,
    has_more: offset + limit < mockCommits.length,
  };
}

/**
 * 12. 获取指定提交的完整详情与改动文件列表
 */
export async function getCommitDetails(
  repoPath: string,
  commitId: string
): Promise<CommitDetail> {
  if (isTauriEnvironment()) {
    return await callIpc<CommitDetail>('get_commit_details', {
      repo_path: repoPath,
      commit_id: commitId,
    });
  }

  const node = mockCommits.find((c) => c.sha === commitId || c.short_sha === commitId);
  return {
    sha: node?.sha || commitId,
    short_sha: node?.short_sha || commitId.substring(0, 7),
    author_name: node?.author_name || 'Rust Dev',
    author_email: node?.author_email || 'dev@mygit.com',
    committer_name: node?.author_name || 'Rust Dev',
    committer_email: node?.author_email || 'dev@mygit.com',
    timestamp: node?.timestamp || Math.floor(Date.now() / 1000),
    message: node?.message || node?.summary || 'Commit message details',
    parent_shas: node?.parent_shas || [],
    total_additions: 128,
    total_deletions: 42,
    changed_files: [
      {
        path: 'src/components/CommitGraph/CanvasGraph.tsx',
        status: 'MODIFIED',
        additions: 85,
        deletions: 22,
      },
      {
        path: 'src/types/git.ts',
        status: 'ADDED',
        additions: 43,
        deletions: 0,
      },
      {
        path: 'src-tauri/src/git/graph_builder.rs',
        status: 'MODIFIED',
        additions: 0,
        deletions: 20,
      },
    ],
  };
}

/**
 * 13. 检出/切换指定分支
 */
export async function checkoutBranch(repoPath: string, branchName: string): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('checkout_branch', {
      repo_path: repoPath,
      branch_name: branchName,
    });
  }
  mockCurrentBranch = branchName;
  return `Switched to branch '${branchName}'`;
}

/**
 * 14. 新建分支
 */
export async function createBranch(
  repoPath: string,
  branchName: string,
  checkout: boolean = true
): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('create_branch', {
      repo_path: repoPath,
      branch_name: branchName,
      checkout,
    });
  }
  if (checkout) {
    mockCurrentBranch = branchName;
  }
  return `Created branch '${branchName}'`;
}

/**
 * 15b. 获取仓库关联的远程仓库名称列表（无关联返回空数组）
 */
export async function getRemotes(repoPath: string): Promise<string[]> {
  if (isTauriEnvironment()) {
    return await callIpc<string[]>('get_remotes', { repo_path: repoPath });
  }
  // 浏览器预览 Mock：默认无关联远程，走“跳过推送”分支
  return [];
}

/**
 * 15. 删除本地分支
 */
export async function deleteBranch(
  repoPath: string,
  branchName: string,
  force: boolean = false
): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('delete_branch', {
      repo_path: repoPath,
      branch_name: branchName,
      force,
    });
  }
  return `Deleted branch '${branchName}'`;
}

/**
 * 16. 推送至远程仓库
 */
export async function push(
  repoPath: string,
  remote?: string,
  branch?: string,
  force: boolean = false
): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('git_push', {
      repo_path: repoPath,
      remote: remote || null,
      branch: branch || null,
      force,
    });
  }
  return 'Everything up-to-date';
}

/**
 * 17. 从远程仓库拉取更新
 */
export async function pull(
  repoPath: string,
  remote?: string,
  branch?: string
): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('git_pull', {
      repo_path: repoPath,
      remote: remote || null,
      branch: branch || null,
    });
  }
  return 'Already up to date.';
}

/**
 * 18. 从远程抓取更新
 */
export async function fetch(repoPath: string, remote?: string): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('git_fetch', {
      repo_path: repoPath,
      remote: remote || null,
    });
  }
  return 'Fetch completed.';
}

/**
 * 19. 保存工作区修改到 Stash
 */
export async function stashSave(
  repoPath: string,
  message?: string,
  includeUntracked: boolean = true
): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('stash_save', {
      repo_path: repoPath,
      message: message || null,
      include_untracked: includeUntracked,
    });
  }
  return 'Saved working directory and index state WIP';
}

/**
 * 20. 恢复/弹出 Stash
 */
export async function stashPop(repoPath: string, index?: number): Promise<string> {
  if (isTauriEnvironment()) {
    return await callIpc<string>('stash_pop', {
      repo_path: repoPath,
      index: index !== undefined ? index : null,
    });
  }
  return 'Dropped refs/stash@{0}';
}

/**
 * 21. 获取 Stash 列表
 */
export async function stashList(repoPath: string): Promise<string[]> {
  if (isTauriEnvironment()) {
    return await callIpc<string[]>('stash_list', {
      repo_path: repoPath,
    });
  }
  return [];
}
