/**
 * 顶部导航栏组件 (Header)
 * 承载品牌标识、视图模式切换（工作区变动 vs 提交图谱）及仓库状态指示
 */

import React from 'react';
import {
  FileDiff,
  GitGraph,
  FolderGit2,
  RefreshCw,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const Header: React.FC = () => {
  const {
    activeView,
    setActiveView,
    repoInfo,
    status,
    loading,
    refreshStatus,
  } = useGitStore();

  const totalChanges = status.staged.length + status.unstaged.length + status.untracked.length;

  const viewTabClass = (active: boolean) =>
    `px-3 py-1 text-xs font-medium rounded-[5px] flex items-center gap-1.5 transition-colors ${
      active
        ? 'bg-git-active text-git-text'
        : 'text-git-muted hover:text-git-text'
    }`;

  return (
    <header className="h-12 bg-git-panel border-b border-git-border px-4 flex items-center justify-between shrink-0 select-none z-10">
      {/* 左侧品牌 */}
      <div className="flex items-center gap-2.5">
        <div className="w-7 h-7 rounded-md bg-git-overlay border border-git-border flex items-center justify-center">
          <FolderGit2 className="w-4 h-4 text-git-accent" />
        </div>
        <span className="font-semibold text-sm text-git-text tracking-tight">my-git</span>
      </div>

      {/* 中间视图切换 */}
      <div className="flex items-center p-[3px] gap-0.5 bg-git-bg rounded-md border border-git-border">
        <button
          onClick={() => setActiveView('changes')}
          className={viewTabClass(activeView === 'changes')}
        >
          <FileDiff className="w-3.5 h-3.5" />
          <span>变动</span>
          {totalChanges > 0 && (
            <span
              className={`text-[10px] font-mono leading-4 px-1.5 rounded-full ${
                activeView === 'changes'
                  ? 'bg-git-accentEm text-white'
                  : 'bg-git-overlay text-git-muted'
              }`}
            >
              {totalChanges}
            </span>
          )}
        </button>

        <button
          onClick={() => setActiveView('history')}
          className={viewTabClass(activeView === 'history')}
        >
          <GitGraph className="w-3.5 h-3.5" />
          <span>历史</span>
        </button>
      </div>

      {/* 右侧仓库状态与刷新 */}
      <div className="flex items-center gap-3">
        {repoInfo && (
          <div className="flex items-center gap-1.5 text-xs">
            {status.is_clean ? (
              <span className="flex items-center gap-1.5 text-git-muted">
                <span className="w-1.5 h-1.5 rounded-full bg-git-added" />
                工作区整洁
              </span>
            ) : (
              <span className="flex items-center gap-1.5 text-git-modified">
                <span className="w-1.5 h-1.5 rounded-full bg-git-modified" />
                {totalChanges} 处未提交变动
              </span>
            )}
          </div>
        )}

        <button
          onClick={() => refreshStatus()}
          disabled={loading}
          title="刷新状态"
          className="p-1.5 rounded-md text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50"
        >
          <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
        </button>
      </div>
    </header>
  );
};
