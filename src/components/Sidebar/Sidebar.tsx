/**
 * 侧边栏组件 (Sidebar)
 * 工作区扫描 + 多仓库管理 + 分支列表
 */

import React, { useState } from 'react';
import {
  FolderGit2,
  GitBranch,
  Search,
  Check,
  Globe,
  RefreshCw,
  FolderOpen,
  FolderSearch,
  Plus,
  X,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

import type { BranchItem } from '../../types/git';

const getBranchName = (b: string | BranchItem): string =>
  typeof b === 'string' ? b : b.name;

export const Sidebar: React.FC = () => {
  const {
    repoPath,
    repoInfo,
    branches,
    currentBranch,
    loading,
    openRepo,
    refreshStatus,
    repositories,
    workspaceRoot,
    scanning,
    removeRepository,
    scanWorkspace,
    pickAndOpenRepo,
    pickAndScanWorkspace,
  } = useGitStore();

  const [inputPath, setInputPath] = useState(repoPath);
  const [repoQuery, setRepoQuery] = useState('');
  const [filterKeyword, setFilterKeyword] = useState('');
  const [isLocalExpanded, setIsLocalExpanded] = useState(true);
  const [isRemoteExpanded, setIsRemoteExpanded] = useState(true);
  const [isReposExpanded, setIsReposExpanded] = useState(true);

  // 手动输入路径添加仓库
  const handleOpenRepo = (e: React.FormEvent) => {
    e.preventDefault();
    if (inputPath.trim()) {
      openRepo(inputPath.trim());
      setInputPath('');
    }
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

  return (
    <aside className="w-64 min-w-[240px] max-w-[320px] bg-slate-900 border-r border-slate-800 flex flex-col h-full select-none">
      {/* 工作区扫描栏 */}
      <div className="p-3 border-b border-slate-800 bg-slate-900/80 backdrop-blur">
        <div className="flex items-center justify-between mb-2">
          <div className="flex items-center space-x-2 text-xs font-semibold text-slate-300">
            <FolderSearch className="w-4 h-4 text-sky-400" />
            <span>工作区</span>
          </div>
          <button
            onClick={() => scanWorkspace(undefined, 3)}
            disabled={scanning || !workspaceRoot}
            title={workspaceRoot ? '重新扫描工作区' : '请先选择工作区'}
            className="p-1 rounded text-slate-400 hover:text-slate-200 hover:bg-slate-800 transition-colors disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${scanning ? 'animate-spin text-sky-400' : ''}`} />
          </button>
        </div>

        <div
          className="text-[10px] text-slate-400 truncate font-mono mb-2"
          title={workspaceRoot || '尚未选择工作区根目录'}
        >
          {workspaceRoot || '尚未选择工作区根目录'}
        </div>

        <div className="flex gap-1.5">
          <button
            onClick={() => pickAndScanWorkspace()}
            disabled={scanning}
            title="选择文件夹并扫描其下所有 Git 仓库"
            className="flex-1 px-2 py-1 bg-sky-600 hover:bg-sky-500 text-white rounded text-xs font-medium transition-colors flex items-center justify-center gap-1 shadow-sm disabled:opacity-50"
          >
            <FolderSearch className="w-3.5 h-3.5" />
            <span>{scanning ? '扫描中...' : '选择文件夹扫描'}</span>
          </button>
          <button
            onClick={() => pickAndOpenRepo()}
            disabled={loading}
            title="选择单个 Git 仓库文件夹打开"
            className="px-2 py-1 bg-slate-800 hover:bg-slate-700 text-slate-200 rounded text-xs font-medium transition-colors flex items-center gap-1 disabled:opacity-50"
          >
            <FolderOpen className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* 多仓库列表 */}
      <div className="border-b border-slate-800 flex flex-col max-h-[38%]">
        <button
          onClick={() => setIsReposExpanded(!isReposExpanded)}
          className="w-full flex items-center justify-between px-3 py-2 text-xs font-semibold text-slate-300 hover:text-white transition-colors"
        >
          <div className="flex items-center gap-1.5">
            <FolderGit2 className="w-4 h-4 text-sky-400" />
            <span>仓库 ({repositories.length})</span>
          </div>
          <span className="text-[10px] text-slate-500">{isReposExpanded ? '−' : '+'}</span>
        </button>

        {isReposExpanded && (
          <>
            <div className="px-2 pb-1.5">
              <div className="relative">
                <Search className="w-3.5 h-3.5 absolute left-2.5 top-2 text-slate-500" />
                <input
                  type="text"
                  value={repoQuery}
                  onChange={(e) => setRepoQuery(e.target.value)}
                  placeholder="搜索仓库..."
                  className="w-full pl-8 pr-2.5 py-1 text-xs bg-slate-950 border border-slate-800 rounded text-slate-300 placeholder-slate-500 focus:outline-none focus:border-slate-600"
                />
              </div>
            </div>

            <div className="flex-1 overflow-y-auto px-2 pb-1 space-y-0.5">
              {filteredRepos.map((repo) => {
                const isActive = repo.path === repoInfo?.path || repo.path === repoPath;
                return (
                  <div
                    key={repo.path}
                    className={`group flex items-center gap-1 px-2 py-1.5 rounded text-xs transition-colors cursor-pointer ${
                      isActive
                        ? 'bg-sky-900/40 text-sky-200 border-l-2 border-sky-400'
                        : 'text-slate-300 hover:bg-slate-800/80 hover:text-white'
                    }`}
                    onClick={() => {
                      if (!isActive) openRepo(repo.path);
                    }}
                    title={repo.path}
                  >
                    <div className="flex-1 min-w-0">
                      <div className="font-medium truncate flex items-center gap-1.5">
                        {isActive && <Check className="w-3 h-3 text-sky-400 shrink-0" />}
                        <span className="truncate">{repo.name}</span>
                      </div>
                      <div className="text-[10px] text-slate-500 truncate font-mono mt-0.5">
                        {repo.path}
                      </div>
                      {repo.current_branch && (
                        <div className="text-[10px] text-slate-400 font-mono mt-0.5 truncate">
                          ⎇ {repo.current_branch}
                        </div>
                      )}
                    </div>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        removeRepository(repo.path);
                      }}
                      title="从列表移除（不删除磁盘文件）"
                      className="p-1 rounded opacity-0 group-hover:opacity-100 text-slate-500 hover:text-red-400 hover:bg-slate-700 transition-all shrink-0"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                );
              })}
              {filteredRepos.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">
                  {repositories.length === 0
                    ? '暂无仓库，请选择文件夹扫描或手动添加'
                    : '未找到匹配的仓库'}
                </div>
              )}
            </div>

            {/* 手动输入兜底 */}
            <form onSubmit={handleOpenRepo} className="flex gap-1.5 p-2 border-t border-slate-800/60">
              <input
                type="text"
                value={inputPath}
                onChange={(e) => setInputPath(e.target.value)}
                placeholder="手动输入路径回车添加..."
                className="flex-1 px-2 py-1 text-[11px] bg-slate-950 border border-slate-700 rounded text-slate-200 placeholder-slate-500 focus:outline-none focus:border-sky-500 font-mono min-w-0"
              />
              <button
                type="submit"
                disabled={loading || !inputPath.trim()}
                title="手动添加仓库"
                className="px-2 py-1 bg-slate-800 hover:bg-slate-700 text-slate-200 rounded text-xs transition-colors flex items-center disabled:opacity-50 shrink-0"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
            </form>
          </>
        )}
      </div>

      {/* 当前仓库信息 + 分支 */}
      <div className="px-3 py-2 border-b border-slate-800 bg-slate-950/40">
        <div className="flex items-center justify-between">
          <div className="text-[11px] font-semibold text-slate-400 uppercase tracking-wider flex items-center gap-1.5">
            <span>当前分支</span>
          </div>
          <button
            onClick={() => refreshStatus()}
            disabled={loading}
            title="刷新仓库状态"
            className="p-1 rounded text-slate-400 hover:text-slate-200 hover:bg-slate-800 transition-colors disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin text-sky-400' : ''}`} />
          </button>
        </div>
        {repoInfo ? (
          <>
            <div className="text-xs font-medium text-slate-200 truncate mt-1" title={repoInfo.name}>
              {repoInfo.name}
            </div>
            <div className="flex items-center space-x-2 mt-1.5 px-2.5 py-1.5 bg-sky-950/40 border border-sky-800/50 rounded-md text-sky-300 font-mono text-xs">
              <GitBranch className="w-3.5 h-3.5 text-sky-400 shrink-0" />
              <span className="font-semibold truncate">{currentBranch || 'HEAD'}</span>
              <span className="ml-auto w-2 h-2 rounded-full bg-emerald-400 animate-pulse"></span>
            </div>
            {repoInfo?.is_detached && (
              <span className="inline-block mt-1.5 text-[10px] bg-amber-500/20 text-amber-300 px-1.5 py-0.5 rounded">
                游离 HEAD
              </span>
            )}
          </>
        ) : (
          <div className="text-[11px] text-slate-500 italic mt-1">尚未打开仓库</div>
        )}
      </div>

      {/* 分支快速搜索框 */}
      <div className="p-2 border-b border-slate-800">
        <div className="relative">
          <Search className="w-3.5 h-3.5 absolute left-2.5 top-2 text-slate-500" />
          <input
            type="text"
            value={filterKeyword}
            onChange={(e) => setFilterKeyword(e.target.value)}
            placeholder="搜索分支..."
            className="w-full pl-8 pr-2.5 py-1 text-xs bg-slate-950 border border-slate-800 rounded text-slate-300 placeholder-slate-500 focus:outline-none focus:border-slate-600"
          />
        </div>
      </div>

      {/* 分支树列表区 */}
      <div className="flex-1 overflow-y-auto px-2 py-2 space-y-3">
        {/* 本地分支 */}
        <div>
          <button
            onClick={() => setIsLocalExpanded(!isLocalExpanded)}
            className="w-full flex items-center justify-between px-2 py-1 text-xs font-semibold text-slate-400 hover:text-slate-200 transition-colors"
          >
            <div className="flex items-center gap-1.5">
              <GitBranch className="w-3.5 h-3.5 text-slate-400" />
              <span>本地分支 ({filteredLocal.length})</span>
            </div>
            <span className="text-[10px] text-slate-500">{isLocalExpanded ? '−' : '+'}</span>
          </button>

          {isLocalExpanded && (
            <ul className="mt-1 space-y-0.5">
              {filteredLocal.map((branch) => {
                const branchName = getBranchName(branch);
                const isCurrent =
                  typeof branch === 'object' && branch.is_current !== undefined
                    ? branch.is_current
                    : branchName === currentBranch;
                return (
                  <li key={branchName}>
                    <div
                      className={`group flex items-center justify-between px-2.5 py-1.5 rounded text-xs transition-colors font-mono cursor-pointer ${
                        isCurrent
                          ? 'bg-sky-900/40 text-sky-200 font-semibold border-l-2 border-sky-400'
                          : 'text-slate-300 hover:bg-slate-800/80 hover:text-white'
                      }`}
                    >
                      <div className="flex items-center gap-2 truncate">
                        {isCurrent ? (
                          <Check className="w-3.5 h-3.5 text-sky-400 shrink-0" />
                        ) : (
                          <span className="w-3.5 h-3.5 inline-block shrink-0" />
                        )}
                        <span className="truncate">{branchName}</span>
                      </div>
                      {isCurrent && (
                        <span className="text-[10px] bg-sky-500/20 text-sky-300 px-1 rounded uppercase">
                          HEAD
                        </span>
                      )}
                    </div>
                  </li>
                );
              })}
              {filteredLocal.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">未找到匹配的本地分支</div>
              )}
            </ul>
          )}
        </div>

        {/* 远程分支 */}
        <div>
          <button
            onClick={() => setIsRemoteExpanded(!isRemoteExpanded)}
            className="w-full flex items-center justify-between px-2 py-1 text-xs font-semibold text-slate-400 hover:text-slate-200 transition-colors"
          >
            <div className="flex items-center gap-1.5">
              <Globe className="w-3.5 h-3.5 text-slate-400" />
              <span>远程分支 ({filteredRemote.length})</span>
            </div>
            <span className="text-[10px] text-slate-500">{isRemoteExpanded ? '−' : '+'}</span>
          </button>

          {isRemoteExpanded && (
            <ul className="mt-1 space-y-0.5">
              {filteredRemote.map((branch) => {
                const branchName = getBranchName(branch);
                return (
                  <li key={branchName}>
                    <div className="flex items-center px-2.5 py-1.5 rounded text-xs text-slate-400 hover:bg-slate-800/60 hover:text-slate-200 transition-colors font-mono cursor-pointer truncate">
                      <span className="truncate">{branchName}</span>
                    </div>
                  </li>
                );
              })}
              {filteredRemote.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">未找到匹配的远程分支</div>
              )}
            </ul>
          )}
        </div>
      </div>
    </aside>
  );
};
