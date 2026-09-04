/**
 * Git 响应式全局状态管理器 (基于 Zustand)
 * 管理仓库信息、分支、工作区/暂存区三态文件、Diff 详情与提交拓扑历史
 */

import { create } from 'zustand';
import type {
  RepositoryInfo,
  BranchList,
  RepoStatus,
  FileStatusItem,
  FileDiff,
  CommitNode,
  CommitDetail,
  GitError,
} from '../types/git';
import * as api from '../api/git';

export interface GitStoreState {
  // 仓库与分支
  repoPath: string;
  repoInfo: RepositoryInfo | null;
  branches: BranchList | null;
  currentBranch: string | null;

  // 多仓库管理工作区
  repositories: RepositoryInfo[];
  workspaceRoot: string | null;
  scanning: boolean;

  // 工作区与文件变动
  status: RepoStatus;
  selectedFile: FileStatusItem | null;
  fileDiff: FileDiff | null;
  diffLoading: boolean;

  // 提交历史与分支图谱
  commits: CommitNode[];
  totalCommits: number;
  selectedCommit: CommitNode | null;
  commitDetail: CommitDetail | null;
  detailLoading: boolean;

  // UI 与全局交互状态
  activeView: 'changes' | 'history';
  loading: boolean;
  error: GitError | null;
  notice: { kind: 'success' | 'info'; message: string } | null;

  // 操作 Actions
  openRepo: (path: string) => Promise<void>;
  addRepository: (path: string) => Promise<void>;
  removeRepository: (path: string) => void;
  scanWorkspace: (rootPath?: string, maxDepth?: number) => Promise<void>;
  pickAndOpenRepo: () => Promise<void>;
  pickAndScanWorkspace: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  stageFiles: (paths: string[]) => Promise<void>;
  unstageFiles: (paths: string[]) => Promise<void>;
  stageAll: () => Promise<void>;
  unstageAll: () => Promise<void>;
  discardChanges: (paths: string[]) => Promise<void>;
  createCommit: (message: string, authorName?: string, authorEmail?: string) => Promise<void>;
  quickCommitAndPush: (
    message: string,
    authorName?: string,
    authorEmail?: string
  ) => Promise<{ committed: boolean; pushed: boolean }>;
  selectFile: (file: FileStatusItem | null) => Promise<void>;
  loadCommits: (limit?: number, offset?: number) => Promise<void>;
  selectCommit: (commit: CommitNode | null) => Promise<void>;
  setActiveView: (view: 'changes' | 'history') => void;
  clearError: () => void;
  clearNotice: () => void;

  // 远程同步与分支高级操作
  syncLoading: boolean;
  stashes: string[];
  checkoutBranch: (branchName: string) => Promise<void>;
  createBranch: (branchName: string, checkout?: boolean) => Promise<void>;
  deleteBranch: (branchName: string, force?: boolean) => Promise<void>;
  pushRepo: (remote?: string, branch?: string, force?: boolean) => Promise<void>;
  pullRepo: (remote?: string, branch?: string) => Promise<void>;
  fetchRepo: (remote?: string) => Promise<void>;
  stashSave: (message?: string) => Promise<void>;
  stashPop: (index?: number) => Promise<void>;
  loadStashes: () => Promise<void>;
}

const initialStatus: RepoStatus = {
  staged: [],
  unstaged: [],
  untracked: [],
  is_clean: true,
  has_conflicts: false,
};

const REPOS_KEY = 'my-git:repositories';
const WORKSPACE_KEY = 'my-git:workspace-root';

function loadPersistedRepos(): RepositoryInfo[] {
  try {
    const raw = localStorage.getItem(REPOS_KEY);
    if (!raw) return [];
    const list = JSON.parse(raw);
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

function loadPersistedWorkspace(): string | null {
  try {
    return localStorage.getItem(WORKSPACE_KEY);
  } catch {
    return null;
  }
}

function persistRepos(repos: RepositoryInfo[], workspaceRoot: string | null) {
  try {
    localStorage.setItem(REPOS_KEY, JSON.stringify(repos.slice(0, 100)));
    if (workspaceRoot) localStorage.setItem(WORKSPACE_KEY, workspaceRoot);
  } catch {
    /* 忽略配额异常 */
  }
}

function upsertRepo(list: RepositoryInfo[], info: RepositoryInfo): RepositoryInfo[] {
  const rest = list.filter((r) => r.path !== info.path);
  return [info, ...rest].slice(0, 100);
}

export const useGitStore = create<GitStoreState>((set, get) => ({
  repoPath: 'c:/CodeProject/RustProject/my-git',
  repoInfo: null,
  branches: null,
  currentBranch: null,
  repositories: loadPersistedRepos(),
  workspaceRoot: loadPersistedWorkspace(),
  scanning: false,

  status: initialStatus,
  selectedFile: null,
  fileDiff: null,
  diffLoading: false,

  commits: [],
  totalCommits: 0,
  selectedCommit: null,
  commitDetail: null,
  detailLoading: false,

  activeView: 'changes',
  loading: false,
  syncLoading: false,
  stashes: [],
  error: null,
  notice: null,

  /**
   * 打开指定本地仓库路径，并级联初始化分支、状态和提交历史
   */
  openRepo: async (path: string) => {
    set({ loading: true, error: null });
    try {
      const repoInfo = await api.openRepository(path);
      const branches = await api.getBranches(path);
      const status = await api.getStatus(path);

      set({
        repoPath: path,
        repoInfo,
        branches,
        currentBranch: repoInfo.current_branch || branches.current_branch,
        status,
        selectedFile: null,
        fileDiff: null,
        selectedCommit: null,
        commitDetail: null,
        repositories: upsertRepo(get().repositories, repoInfo),
      });
      persistRepos(get().repositories, get().workspaceRoot);

      // 默认选中第一个变动文件以呈现 Diff
      const firstFile = status.staged[0] || status.unstaged[0] || status.untracked[0] || null;
      if (firstFile) {
        get().selectFile(firstFile);
      }

      // 同步加载提交历史
      await get().loadCommits(100, 0);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INVALID_GIT_REPO',
          message: err?.message || '打开 Git 仓库失败，请检查路径是否正确',
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 添加单个仓库（等价 openRepo，别名语义更清晰）
   */
  addRepository: async (path: string) => {
    await get().openRepo(path);
  },

  /**
   * 从管理列表移除仓库（不删磁盘文件）
   */
  removeRepository: (path: string) => {
    const rest = get().repositories.filter((r) => r.path !== path);
    set({ repositories: rest });
    persistRepos(rest, get().workspaceRoot);
    // 若删的是当前仓库，切到列表首个
    if (get().repoPath === path && rest.length > 0) {
      get().openRepo(rest[0].path);
    }
  },

  /**
   * 扫描工作区根目录下所有 Git 仓库并并入管理列表
   */
  scanWorkspace: async (rootPath?: string, maxDepth = 3) => {
    const root = rootPath || get().workspaceRoot;
    if (!root) return;
    set({ scanning: true, error: null });
    try {
      const found = await api.scanRepositories(root, maxDepth);
      const merged = [...found, ...get().repositories];
      const dedup = merged.filter(
        (r, i) => merged.findIndex((x) => x.path === r.path) === i
      );
      set({ repositories: dedup, workspaceRoot: root });
      persistRepos(dedup, root);
      // 首次扫描且当前无仓库时自动打开第一个
      if (!get().repoInfo && dedup.length > 0) {
        await get().openRepo(dedup[0].path);
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INVALID_GIT_REPO',
          message: err?.message || '扫描工作区失败',
          details: err?.details,
        },
      });
    } finally {
      set({ scanning: false });
    }
  },

  /**
   * 原生文件夹选择单个仓库并打开
   */
  pickAndOpenRepo: async () => {
    const dir = await api.pickDirectory('选择 Git 仓库文件夹');
    if (dir) await get().openRepo(dir);
  },

  /**
   * 原生文件夹选择工作区根目录并扫描全部仓库
   */
  pickAndScanWorkspace: async () => {
    const dir = await api.pickDirectory('选择工作区根目录（扫描其下所有 Git 仓库）');
    if (dir) await get().scanWorkspace(dir, 3);
  },

  /**
   * 刷新当前仓库状态
   */
  refreshStatus: async () => {
    const { repoPath, selectedFile } = get();
    if (!repoPath) return;
    try {
      const status = await api.getStatus(repoPath);
      const branches = await api.getBranches(repoPath);
      set({
        status,
        branches,
        currentBranch: branches.current_branch,
      });

      // 如果当前选中的文件仍在变动列表中，刷新其 Diff
      if (selectedFile) {
        const stillExists =
          status.staged.some((f) => f.path === selectedFile.path) ||
          status.unstaged.some((f) => f.path === selectedFile.path) ||
          status.untracked.some((f) => f.path === selectedFile.path);

        if (stillExists) {
          get().selectFile(selectedFile);
        } else {
          // 挑选下一个可用的文件
          const next = status.staged[0] || status.unstaged[0] || status.untracked[0] || null;
          get().selectFile(next);
        }
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'UNKNOWN',
          message: err?.message || '刷新状态失败',
        },
      });
    }
  },

  /**
   * 暂存指定的一个或多个文件
   */
  stageFiles: async (paths: string[]) => {
    const { repoPath } = get();
    if (!repoPath || paths.length === 0) return;
    try {
      const updatedStatus = await api.stageFiles(repoPath, paths);
      set({ status: updatedStatus });
      // 重新拉取 Diff
      const { selectedFile } = get();
      if (selectedFile && paths.includes(selectedFile.path)) {
        get().selectFile({ ...selectedFile, is_staged: true });
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INDEX_LOCKED',
          message: err?.message || '暂存文件操作失败',
          details: err?.details,
        },
      });
    }
  },

  /**
   * 取消暂存指定的一个或多个文件
   */
  unstageFiles: async (paths: string[]) => {
    const { repoPath } = get();
    if (!repoPath || paths.length === 0) return;
    try {
      const updatedStatus = await api.unstageFiles(repoPath, paths);
      set({ status: updatedStatus });
      const { selectedFile } = get();
      if (selectedFile && paths.includes(selectedFile.path)) {
        get().selectFile({ ...selectedFile, is_staged: false });
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INDEX_LOCKED',
          message: err?.message || '撤销暂存操作失败',
          details: err?.details,
        },
      });
    }
  },

  /**
   * 暂存工作区全部变动
   */
  stageAll: async () => {
    const { repoPath } = get();
    if (!repoPath) return;
    try {
      const updatedStatus = await api.stageAll(repoPath);
      set({ status: updatedStatus });
      const { selectedFile } = get();
      if (selectedFile) {
        get().selectFile({ ...selectedFile, is_staged: true });
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INDEX_LOCKED',
          message: err?.message || '全部暂存操作失败',
        },
      });
    }
  },

  /**
   * 撤销全部已暂存文件
   */
  unstageAll: async () => {
    const { repoPath } = get();
    if (!repoPath) return;
    try {
      const updatedStatus = await api.unstageAll(repoPath);
      set({ status: updatedStatus });
      const { selectedFile } = get();
      if (selectedFile) {
        get().selectFile({ ...selectedFile, is_staged: false });
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'INDEX_LOCKED',
          message: err?.message || '撤销全部暂存失败',
        },
      });
    }
  },

  /**
   * 放弃未暂存工作区变动
   */
  discardChanges: async (paths: string[]) => {
    const { repoPath } = get();
    if (!repoPath || paths.length === 0) return;
    try {
      const updatedStatus = await api.discardChanges(repoPath, paths);
      set({ status: updatedStatus });
      const { selectedFile } = get();
      if (selectedFile && paths.includes(selectedFile.path)) {
        const next =
          updatedStatus.staged[0] ||
          updatedStatus.unstaged[0] ||
          updatedStatus.untracked[0] ||
          null;
        get().selectFile(next);
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'FILE_LOCKED',
          message: err?.message || '丢弃变动失败',
          details: err?.details,
        },
      });
    }
  },

  /**
   * 执行原子提交
   */
  createCommit: async (message: string, authorName?: string, authorEmail?: string) => {
    const { repoPath, status } = get();
    if (!repoPath) return;
    if (status.staged.length === 0) {
      set({
        error: {
          code: 'EMPTY_INDEX',
          message: '暂存区暂无变动，无法创建空提交',
        },
      });
      return;
    }
    if (!message.trim()) {
      set({
        error: {
          code: 'EMPTY_COMMIT_MESSAGE',
          message: '提交说明不能为空',
        },
      });
      return;
    }

    set({ loading: true });
    try {
      await api.commit(repoPath, message, authorName, authorEmail);
      // 提交后重刷工作区与提交历史
      await get().refreshStatus();
      await get().loadCommits(100, 0);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'UNKNOWN',
          message: err?.message || '提交失败',
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 一键 add → commit → push（无关联远程时跳过推送）
   * 返回 { committed, pushed } 供调用方决定是否清空输入框等后续动作
   */
  quickCommitAndPush: async (message: string, authorName?: string, authorEmail?: string) => {
    const { repoPath, status } = get();
    if (!repoPath) return { committed: false, pushed: false };
    if (!message.trim()) {
      set({
        error: {
          code: 'EMPTY_COMMIT_MESSAGE',
          message: '提交说明不能为空',
        },
      });
      return { committed: false, pushed: false };
    }
    const hasChanges =
      status.staged.length > 0 || status.unstaged.length > 0 || status.untracked.length > 0;
    if (!hasChanges) {
      set({
        error: {
          code: 'EMPTY_INDEX',
          message: '工作区没有可提交的变动，无需提交',
        },
      });
      return { committed: false, pushed: false };
    }

    set({ loading: true, syncLoading: true, error: null, notice: null });
    try {
      // 1. 全部暂存
      const staged = await api.stageAll(repoPath);
      set({ status: staged });
      if (staged.staged.length === 0) {
        set({
          error: {
            code: 'EMPTY_INDEX',
            message: '暂存后仍无可提交内容（可能仅剩忽略文件），已终止',
          },
        });
        return { committed: false, pushed: false };
      }

      // 2. 原子提交
      await api.commit(repoPath, message, authorName, authorEmail);
      await get().refreshStatus();
      await get().loadCommits(100, 0);

      // 3. 无关联远程则跳过推送
      const remotes = await api.getRemotes(repoPath);
      if (remotes.length === 0) {
        set({
          notice: {
            kind: 'info',
            message: '提交成功，未检测到关联的远程仓库，已跳过推送',
          },
        });
        return { committed: true, pushed: false };
      }

      // 4. 推送至默认远程与当前分支
      try {
        await api.push(repoPath);
        await get().loadCommits(100, 0);
        await get().refreshStatus();
        set({
          notice: {
            kind: 'success',
            message: '一键提交并推送成功',
          },
        });
        return { committed: true, pushed: true };
      } catch (pushErr: any) {
        set({
          error: {
            code: pushErr?.code || 'PUSH_FAILED',
            message: `提交成功，但推送失败：${pushErr?.message || '未知错误'}`,
            details: pushErr?.details,
          },
        });
        return { committed: true, pushed: false };
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'UNKNOWN',
          message: err?.message || '一键提交失败',
          details: err?.details,
        },
      });
      return { committed: false, pushed: false };
    } finally {
      set({ loading: false, syncLoading: false });
    }
  },

  /**
   * 选中特定变动文件并加载对应 Diff
   */
  selectFile: async (file: FileStatusItem | null) => {
    set({ selectedFile: file });
    if (!file) {
      set({ fileDiff: null, diffLoading: false });
      return;
    }

    const { repoPath } = get();
    if (!repoPath) return;

    set({ diffLoading: true });
    try {
      const diff = await api.getFileDiff(repoPath, file.path, file.is_staged);
      set({ fileDiff: diff });
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'FILE_NOT_FOUND',
          message: err?.message || '获取代码差异失败',
        },
      });
    } finally {
      set({ diffLoading: false });
    }
  },

  /**
   * 加载提交拓扑历史
   */
  loadCommits: async (limit: number = 100, offset: number = 0) => {
    const { repoPath } = get();
    if (!repoPath) return;
    try {
      const page = await api.getCommitHistory(repoPath, limit, offset);
      set({
        commits: page.commits,
        totalCommits: page.total,
      });
      if (page.commits.length > 0 && !get().selectedCommit) {
        get().selectCommit(page.commits[0]);
      }
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'UNKNOWN',
          message: err?.message || '加载提交历史失败',
        },
      });
    }
  },

  /**
   * 选中特定提交并加载完整详情
   */
  selectCommit: async (commit: CommitNode | null) => {
    set({ selectedCommit: commit });
    if (!commit) {
      set({ commitDetail: null, detailLoading: false });
      return;
    }

    const { repoPath } = get();
    if (!repoPath) return;

    set({ detailLoading: true });
    try {
      const detail = await api.getCommitDetails(repoPath, commit.sha);
      set({ commitDetail: detail });
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'COMMIT_NOT_FOUND',
          message: err?.message || '获取提交详情失败',
        },
      });
    } finally {
      set({ detailLoading: false });
    }
  },

  setActiveView: (view: 'changes' | 'history') => set({ activeView: view }),
  clearError: () => set({ error: null }),
  clearNotice: () => set({ notice: null }),

  /**
   * 检出/切换分支
   */
  checkoutBranch: async (branchName: string) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ loading: true, error: null });
    try {
      await api.checkoutBranch(repoPath, branchName);
      await get().openRepo(repoPath);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'CHECKOUT_FAILED',
          message: err?.message || `切换分支 '${branchName}' 失败`,
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 新建分支
   */
  createBranch: async (branchName: string, checkout: boolean = true) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ loading: true, error: null });
    try {
      await api.createBranch(repoPath, branchName, checkout);
      await get().openRepo(repoPath);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'CREATE_BRANCH_FAILED',
          message: err?.message || `创建分支 '${branchName}' 失败`,
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 删除本地分支
   */
  deleteBranch: async (branchName: string, force: boolean = false) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ loading: true, error: null });
    try {
      await api.deleteBranch(repoPath, branchName, force);
      const branches = await api.getBranches(repoPath);
      set({ branches });
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'DELETE_BRANCH_FAILED',
          message: err?.message || `删除分支 '${branchName}' 失败`,
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 推送至远程仓库
   */
  pushRepo: async (remote?: string, branch?: string, force: boolean = false) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ syncLoading: true, error: null });
    try {
      await api.push(repoPath, remote, branch, force);
      await get().loadCommits(100, 0);
      await get().refreshStatus();
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'PUSH_FAILED',
          message: err?.message || '推送到远程失败',
          details: err?.details,
        },
      });
    } finally {
      set({ syncLoading: false });
    }
  },

  /**
   * 从远程仓库拉取更新
   */
  pullRepo: async (remote?: string, branch?: string) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ syncLoading: true, error: null });
    try {
      await api.pull(repoPath, remote, branch);
      await get().openRepo(repoPath);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'PULL_FAILED',
          message: err?.message || '拉取远程更新失败',
          details: err?.details,
        },
      });
    } finally {
      set({ syncLoading: false });
    }
  },

  /**
   * 抓取远程更新
   */
  fetchRepo: async (remote?: string) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ syncLoading: true, error: null });
    try {
      await api.fetch(repoPath, remote);
      const branches = await api.getBranches(repoPath);
      set({ branches });
      await get().loadCommits(100, 0);
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'FETCH_FAILED',
          message: err?.message || '抓取远程分支失败',
          details: err?.details,
        },
      });
    } finally {
      set({ syncLoading: false });
    }
  },

  /**
   * 暂存到 Stash
   */
  stashSave: async (message?: string) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ loading: true, error: null });
    try {
      await api.stashSave(repoPath, message);
      await get().refreshStatus();
      await get().loadStashes();
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'STASH_FAILED',
          message: err?.message || '保存到 Stash 失败',
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 弹出/恢复最近 Stash
   */
  stashPop: async (index?: number) => {
    const { repoPath } = get();
    if (!repoPath) return;
    set({ loading: true, error: null });
    try {
      await api.stashPop(repoPath, index);
      await get().refreshStatus();
      await get().loadStashes();
    } catch (err: any) {
      set({
        error: {
          code: err?.code || 'STASH_POP_FAILED',
          message: err?.message || '恢复 Stash 失败',
          details: err?.details,
        },
      });
    } finally {
      set({ loading: false });
    }
  },

  /**
   * 获取 Stash 列表
   */
  loadStashes: async () => {
    const { repoPath } = get();
    if (!repoPath) return;
    try {
      const list = await api.stashList(repoPath);
      set({ stashes: list });
    } catch {
      // 忽略
    }
  },
}));
