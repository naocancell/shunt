/**
 * 侧边栏组件 (Sidebar)
 * 参考 VS Code 源代码管理与分支树：
 * 1. 工作区扫描 + 多仓库快速切换
 * 2. 当前检出分支状态指示
 * 3. 本地分支：点击平滑检出切换、一键新建分支 (+)、悬浮安全删除分支 (垃圾桶 + 确认弹窗)
 * 4. 远程分支：点击直接跟踪检出为本地分支
 */

import React, { useState } from 'react';
import {
  FolderGit2,
  GitBranch,
  Search,
  Globe,
  RefreshCw,
  FolderOpen,
  FolderSearch,
  Plus,
  X,
  ChevronDown,
  ChevronRight,
  Trash2,
  Check,
  ArrowRight,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import type { BranchItem } from '../../types/git';
import { ConfirmModal } from '../Common/ConfirmModal';

const getBranchName = (b: string | BranchItem): string =>
  typeof b === 'string' ? b : b.name;

const inputClass =
  'w-full pl-7 pr-2 py-1 text-xs bg-git-bg border border-git-border rounded-md text-git-text placeholder-git-faint focus:outline-none focus:border-git-accentEm transition-colors';

export const Sidebar: React.FC = () => {
  const {
    repoPath,
    repoInfo,
    branches,
    currentBranch,
    loading,
    syncLoading,
    openRepo,
    refreshStatus,
    repositories,
    workspaceRoot,
    scanning,
    removeRepository,
    scanWorkspace,
    pickAndOpenRepo,
    pickAndScanWorkspace,
    checkoutBranch,
    createBranch,
    deleteBranch,
  } = useGitStore();

  const [inputPath, setInputPath] = useState(repoPath);
  const [repoQuery, setRepoQuery] = useState('');
  const [filterKeyword, setFilterKeyword] = useState('');
  const [isLocalExpanded, setIsLocalExpanded] = useState(true);
  const [isRemoteExpanded, setIsRemoteExpanded] = useState(true);
  const [isReposExpanded, setIsReposExpanded] = useState(true);

  // 新建分支交互状态
  const [showNewBranchInput, setShowNewBranchInput] = useState(false);
  const [newBranchName, setNewBranchName] = useState('');

  // 分支删除确认弹窗状态
  const [deleteModalState, setDeleteModalState] = useState<{
    isOpen: boolean;
    branchName: string;
  }>({
    isOpen: false,
    branchName: '',
  });

  // 手动输入路径添加仓库
  const handleOpenRepo = (e: React.FormEvent) => {
    e.preventDefault();
    if (inputPath.trim()) {
      openRepo(inputPath.trim());
      setInputPath('');
    }
  };

  // 创建新分支提交
  const handleCreateBranch = (e: React.FormEvent) => {
    e.preventDefault();
    const name = newBranchName.trim();
    if (!name) return;
    createBranch(name, true);
    setNewBranchName('');
    setShowNewBranchInput(false);
  };

  // 确认删除分支
  const handleConfirmDeleteBranch = () => {
    if (deleteModalState.branchName) {
      deleteBranch(deleteModalState.branchName, true);
    }
    setDeleteModalState({ isOpen: false, branchName: '' });
  };

  const filteredRepos = repositories.filter(
    (r) =>
      r.name.toLowerCase().includes(repoQuery.toLowerCase()) ||
      r.path.toLowerCase().includes(repoQuery.toLowerCase())
  );

  const filteredLocal = (branches?.local_branches || []).filter((b) =>
    getBranchName(b).toLowerCase().includes(filterKeyword.toLowerCase())
  );

  const filteredRemote = (branches?.remote_branches || []).filter((b) =>
    getBranchName(b).toLowerCase().includes(filterKeyword.toLowerCase())
  );

  const sectionHeader =
    'w-full flex items-center justify-between px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-git-muted hover:text-git-text transition-colors';

  return (
    <>
      <aside className="w-64 min-w-[240px] max-w-[320px] bg-git-panel border-r border-git-border flex flex-col h-full select-none">
        {/* 工作区扫描栏 */}
        <div className="p-3 border-b border-git-border">
          <div className="flex items-center justify-between mb-2">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-git-muted">
              工作区
            </span>
            <button
              onClick={() => scanWorkspace(undefined, 3)}
              disabled={scanning || !workspaceRoot}
              title={workspaceRoot ? '重新扫描工作区' : '请先选择工作区'}
              className="p-1 rounded text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${scanning ? 'animate-spin' : ''}`} />
            </button>
          </div>

          <div
            className="text-[10px] text-git-faint truncate font-mono mb-2"
            title={workspaceRoot || '尚未选择工作区根目录'}
          >
            {workspaceRoot || '尚未选择工作区根目录'}
          </div>

          <div className="flex gap-1.5">
            <button
              onClick={() => pickAndScanWorkspace()}
              disabled={scanning}
              title="选择文件夹并扫描其下所有 Git 仓库"
              className="flex-1 px-2 py-1.5 bg-git-accentEm hover:bg-[#388bfd] text-white rounded-md text-xs font-medium transition-colors flex items-center justify-center gap-1.5 disabled:opacity-50"
            >
              <FolderSearch className="w-3.5 h-3.5" />
              <span>{scanning ? '扫描中…' : '扫描文件夹'}</span>
            </button>
            <button
              onClick={() => pickAndOpenRepo()}
              disabled={loading}
              title="打开单个 Git 仓库"
              className="px-2 py-1.5 bg-git-hover hover:bg-git-active text-git-text border border-git-border rounded-md text-xs transition-colors flex items-center disabled:opacity-50"
            >
              <FolderOpen className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* 多仓库列表 */}
        <div className="border-b border-git-border flex flex-col max-h-[30%]">
          <button onClick={() => setIsReposExpanded(!isReposExpanded)} className={sectionHeader}>
            <span className="flex items-center gap-1.5">
              <FolderGit2 className="w-3.5 h-3.5" />
              仓库 ({repositories.length})
            </span>
            {isReposExpanded ? (
              <ChevronDown className="w-3.5 h-3.5" />
            ) : (
              <ChevronRight className="w-3.5 h-3.5" />
            )}
          </button>

          {isReposExpanded && (
            <>
              <div className="px-2.5 pb-1.5">
                <div className="relative">
                  <Search className="w-3.5 h-3.5 absolute left-2 top-1/2 -translate-y-1/2 text-git-faint" />
                  <input
                    type="text"
                    value={repoQuery}
                    onChange={(e) => setRepoQuery(e.target.value)}
                    placeholder="搜索仓库…"
                    className={inputClass}
                  />
                </div>
              </div>

              <div className="flex-1 overflow-y-auto px-2 pb-1.5 space-y-px">
                {filteredRepos.map((repo) => {
                  const isActive = repo.path === repoInfo?.path || repo.path === repoPath;
                  return (
                    <div
                      key={repo.path}
                      className={`group flex items-center gap-1 px-2 py-1.5 rounded-md text-xs cursor-pointer transition-colors border-l-2 ${
                        isActive
                          ? 'bg-git-select border-git-accentEm text-git-text'
                          : 'border-transparent text-git-muted hover:bg-git-hover hover:text-git-text'
                      }`}
                      onClick={() => {
                        if (!isActive) openRepo(repo.path);
                      }}
                      title={repo.path}
                    >
                      <div className="flex-1 min-w-0">
                        <div className="font-medium truncate">{repo.name}</div>
                        <div className="text-[10px] text-git-faint truncate font-mono">
                          {repo.path}
                        </div>
                        {repo.current_branch && (
                          <div className="text-[10px] text-git-muted font-mono mt-0.5 truncate flex items-center gap-1">
                            <GitBranch className="w-2.5 h-2.5 shrink-0" />
                            {repo.current_branch}
                          </div>
                        )}
                      </div>
                      <button
                        onClick={(e) => {
                          e.stopPropagation();
                          removeRepository(repo.path);
                        }}
                        title="从列表移除（不删除磁盘文件）"
                        className="p-1 rounded opacity-0 group-hover:opacity-100 text-git-faint hover:text-git-deleted hover:bg-git-active transition-all shrink-0"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  );
                })}
              </div>

              {/* 手动输入兜底 */}
              <form onSubmit={handleOpenRepo} className="flex gap-1.5 p-2 border-t border-git-borderMuted">
                <input
                  type="text"
                  value={inputPath}
                  onChange={(e) => setInputPath(e.target.value)}
                  placeholder="输入仓库路径，回车添加…"
                  className="flex-1 px-2 py-1 text-[11px] bg-git-bg border border-git-border rounded-md text-git-text placeholder-git-faint focus:outline-none focus:border-git-accentEm font-mono min-w-0 transition-colors"
                />
                <button
                  type="submit"
                  disabled={loading || !inputPath.trim()}
                  title="添加仓库"
                  className="px-2 py-1 bg-git-hover hover:bg-git-active text-git-text border border-git-border rounded-md text-xs transition-colors flex items-center disabled:opacity-50 shrink-0"
                >
                  <Plus className="w-3.5 h-3.5" />
                </button>
              </form>
            </>
          )}
        </div>

        {/* 当前仓库与分支信息 */}
        <div className="px-3 py-2.5 border-b border-git-border">
          <div className="flex items-center justify-between mb-1.5">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-git-muted">
              当前仓库
            </span>
            <button
              onClick={() => refreshStatus()}
              disabled={loading || syncLoading}
              title="刷新仓库状态"
              className="p-1 rounded text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading || syncLoading ? 'animate-spin' : ''}`} />
            </button>
          </div>
          {repoInfo ? (
            <>
              <div className="text-xs font-medium text-git-text truncate" title={repoInfo.name}>
                {repoInfo.name}
              </div>
              <div
                className="flex items-center gap-1.5 mt-1.5 px-2 py-1 bg-git-bg border border-git-border rounded-md text-git-accent font-mono text-xs"
                title={`当前检出分支: ${currentBranch || 'HEAD'}`}
              >
                <GitBranch className="w-3.5 h-3.5 shrink-0" />
                <span className="font-medium truncate">{currentBranch || 'HEAD'}</span>
                {repoInfo?.is_detached && (
                  <span className="ml-auto text-[10px] font-sans bg-git-modifiedBg text-git-modified px-1.5 py-px rounded">
                    游离
                  </span>
                )}
              </div>
            </>
          ) : (
            <div className="text-[11px] text-git-faint">尚未打开仓库</div>
          )}
        </div>

        {/* 分支检索输入 */}
        <div className="px-2.5 py-2 border-b border-git-border">
          <div className="relative">
            <Search className="w-3.5 h-3.5 absolute left-2 top-1/2 -translate-y-1/2 text-git-faint" />
            <input
              type="text"
              value={filterKeyword}
              onChange={(e) => setFilterKeyword(e.target.value)}
              placeholder="过滤分支…"
              className={inputClass}
            />
          </div>
        </div>

        {/* 分支列表与 VS Code 级交互 */}
        <div className="flex-1 overflow-y-auto py-1.5">
          {/* 本地分支 */}
          <div>
            <div className="flex items-center justify-between px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-git-muted">
              <button
                onClick={() => setIsLocalExpanded(!isLocalExpanded)}
                className="flex items-center gap-1.5 hover:text-git-text transition-colors"
              >
                <GitBranch className="w-3.5 h-3.5" />
                <span>本地分支 ({filteredLocal.length})</span>
                {isLocalExpanded ? (
                  <ChevronDown className="w-3.5 h-3.5" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5" />
                )}
              </button>
              {/* 新建分支按钮 (+) */}
              <button
                onClick={() => setShowNewBranchInput(!showNewBranchInput)}
                title="新建分支"
                className="p-1 rounded text-git-muted hover:text-git-text hover:bg-git-hover transition-colors"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
            </div>

            {/* 新建分支内联输入框 */}
            {showNewBranchInput && (
              <form onSubmit={handleCreateBranch} className="px-3 pb-2 pt-0.5 flex gap-1.5">
                <input
                  type="text"
                  autoFocus
                  value={newBranchName}
                  onChange={(e) => setNewBranchName(e.target.value)}
                  placeholder="新分支名称，回车创建…"
                  className="flex-1 px-2 py-1 text-xs bg-git-bg border border-git-accentEm rounded text-git-text font-mono focus:outline-none"
                />
                <button
                  type="submit"
                  disabled={!newBranchName.trim()}
                  className="px-2 py-1 bg-git-accentEm text-white text-xs rounded hover:bg-[#388bfd] disabled:opacity-50"
                  title="确认创建并切换"
                >
                  <Check className="w-3 h-3" />
                </button>
                <button
                  type="button"
                  onClick={() => setShowNewBranchInput(false)}
                  className="p-1 text-git-muted hover:text-git-text rounded hover:bg-git-hover"
                  title="取消"
                >
                  <X className="w-3 h-3" />
                </button>
              </form>
            )}

            {isLocalExpanded && (
              <ul className="px-2 space-y-px">
                {filteredLocal.map((branch) => {
                  const branchName = getBranchName(branch);
                  const isCurrent =
                    typeof branch === 'object' && branch.is_current !== undefined
                      ? branch.is_current
                      : branchName === currentBranch;

                  return (
                    <li key={branchName}>
                      <div
                        onClick={() => {
                          if (!isCurrent) {
                            checkoutBranch(branchName);
                          }
                        }}
                        className={`group flex items-center justify-between px-2 py-1.5 rounded-md text-xs transition-colors font-mono border-l-2 cursor-pointer ${
                          isCurrent
                            ? 'bg-git-select border-git-accentEm text-git-text font-medium cursor-default'
                            : 'border-transparent text-git-muted hover:bg-git-hover hover:text-git-text'
                        }`}
                        title={isCurrent ? '当前分支' : `点击切换至分支: ${branchName}`}
                      >
                        <div className="flex items-center gap-1.5 truncate flex-1 min-w-0 mr-1">
                          {isCurrent ? (
                            <Check className="w-3 h-3 text-git-accent shrink-0" />
                          ) : (
                            <GitBranch className="w-3 h-3 text-git-faint group-hover:text-git-muted shrink-0" />
                          )}
                          <span className="truncate">{branchName}</span>
                        </div>

                        {/* 右侧徽章或删除操作 */}
                        <div className="flex items-center gap-1 shrink-0">
                          {isCurrent ? (
                            <span className="text-[9px] font-sans font-semibold bg-git-accentEm/20 text-git-accent px-1.5 py-px rounded uppercase">
                              HEAD
                            </span>
                          ) : (
                            <>
                              {/* 切换提示图标 */}
                              <span className="text-[10px] text-git-faint opacity-0 group-hover:opacity-100 transition-opacity flex items-center gap-0.5">
                                切换
                                <ArrowRight className="w-2.5 h-2.5" />
                              </span>
                              {/* 删除分支 */}
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setDeleteModalState({
                                    isOpen: true,
                                    branchName,
                                  });
                                }}
                                title={`删除本地分支: ${branchName}`}
                                className="p-1 rounded opacity-0 group-hover:opacity-100 text-git-faint hover:text-git-deleted hover:bg-git-deletedBg transition-all"
                              >
                                <Trash2 className="w-3 h-3" />
                              </button>
                            </>
                          )}
                        </div>
                      </div>
                    </li>
                  );
                })}
                {filteredLocal.length === 0 && (
                  <div className="px-3 py-1.5 text-[11px] text-git-faint">无匹配的本地分支</div>
                )}
              </ul>
            )}
          </div>

          {/* 远程分支 */}
          <div className="mt-2">
            <button
              onClick={() => setIsRemoteExpanded(!isRemoteExpanded)}
              className={sectionHeader}
            >
              <span className="flex items-center gap-1.5">
                <Globe className="w-3.5 h-3.5" />
                远程分支 ({filteredRemote.length})
              </span>
              {isRemoteExpanded ? (
                <ChevronDown className="w-3.5 h-3.5" />
              ) : (
                <ChevronRight className="w-3.5 h-3.5" />
              )}
            </button>

            {isRemoteExpanded && (
              <ul className="px-2 space-y-px">
                {filteredRemote.map((branch) => {
                  const branchName = getBranchName(branch);
                  return (
                    <li key={branchName}>
                      <div
                        onClick={() => checkoutBranch(branchName)}
                        title={`点击检出该远程分支至本地: ${branchName}`}
                        className="group flex items-center justify-between px-2 py-1.5 rounded-md text-xs text-git-muted hover:bg-git-hover hover:text-git-text transition-colors font-mono cursor-pointer truncate"
                      >
                        <span className="truncate flex-1 min-w-0 mr-1">{branchName}</span>
                        <span className="text-[10px] text-git-faint opacity-0 group-hover:opacity-100 transition-opacity flex items-center gap-0.5 shrink-0">
                          检出
                          <ArrowRight className="w-2.5 h-2.5" />
                        </span>
                      </div>
                    </li>
                  );
                })}
                {filteredRemote.length === 0 && (
                  <div className="px-3 py-1.5 text-[11px] text-git-faint">无匹配的远程分支</div>
                )}
              </ul>
            )}
          </div>
        </div>
      </aside>

      {/* 删除分支二次确认弹窗 */}
      <ConfirmModal
        isOpen={deleteModalState.isOpen}
        title="删除本地分支？"
        description={`确定要删除分支 "${deleteModalState.branchName}" 吗？如果该分支包含未合并的提交，删除后可能会丢失这些提交。`}
        confirmText="确认删除分支"
        cancelText="取消"
        isDestructive={true}
        onConfirm={handleConfirmDeleteBranch}
        onCancel={() => setDeleteModalState({ isOpen: false, branchName: '' })}
      />
    </>
  );
};
