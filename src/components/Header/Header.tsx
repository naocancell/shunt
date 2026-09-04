/**
 * 顶部导航栏组件 (Header)
 * 承载品牌标识、视图模式切换（工作区变动 vs 提交图谱）、远程同步（Pull/Push/Fetch）、Stash 储藏及刷新
 */

import React, { useState } from 'react';
import {
  FileDiff,
  GitGraph,
  FolderGit2,
  RefreshCw,
  ArrowDownToLine,
  ArrowUpFromLine,
  CloudDownload,
  Archive,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const Header: React.FC = () => {
  const {
    activeView,
    setActiveView,
    repoInfo,
    status,
    loading,
    syncLoading,
    refreshStatus,
    pushRepo,
    pullRepo,
    fetchRepo,
    stashSave,
    stashPop,
    stashes,
    loadStashes,
  } = useGitStore();

  const [stashMenuOpen, setStashMenuOpen] = useState(false);
  const totalChanges = status.staged.length + status.unstaged.length + status.untracked.length;

  const viewTabClass = (active: boolean) =>
    `px-3 py-1 text-xs font-medium rounded-[5px] flex items-center gap-1.5 transition-colors ${
      active
        ? 'bg-git-active text-git-text'
        : 'text-git-muted hover:text-git-text'
    }`;

  const syncBtnClass =
    'px-2.5 py-1 text-xs font-medium rounded-md flex items-center gap-1.5 text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50 border border-git-border';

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

      {/* 右侧远程同步、Stash 与刷新 */}
      <div className="flex items-center gap-2">
        {repoInfo && (
          <>
            {/* 拉取 (Pull) */}
            <button
              onClick={() => pullRepo()}
              disabled={syncLoading || loading}
              title="从远程仓库拉取更新 (git pull)"
              className={syncBtnClass}
            >
              <ArrowDownToLine className={`w-3.5 h-3.5 ${syncLoading ? 'animate-bounce' : ''}`} />
              <span>拉取</span>
            </button>

            {/* 推送 (Push) */}
            <button
              onClick={() => pushRepo()}
              disabled={syncLoading || loading}
              title="推送本地提交至远程仓库 (git push)"
              className="px-2.5 py-1 text-xs font-semibold rounded-md flex items-center gap-1.5 bg-git-accentEm/15 text-git-accent hover:bg-git-accentEm/25 transition-colors disabled:opacity-50 border border-git-accentEm/30"
            >
              <ArrowUpFromLine className={`w-3.5 h-3.5 ${syncLoading ? 'animate-bounce' : ''}`} />
              <span>推送</span>
            </button>

            {/* 抓取 (Fetch) */}
            <button
              onClick={() => fetchRepo()}
              disabled={syncLoading || loading}
              title="抓取所有远程分支更新 (git fetch)"
              className="p-1.5 rounded-md text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50 border border-git-border"
            >
              <CloudDownload className="w-3.5 h-3.5" />
            </button>

            {/* Stash 储藏操作下拉/快捷按钮 */}
            <div className="relative">
              <button
                onClick={() => {
                  loadStashes();
                  setStashMenuOpen(!stashMenuOpen);
                }}
                title="储藏管理 (Stash)"
                className="p-1.5 rounded-md text-git-muted hover:text-git-text hover:bg-git-hover transition-colors border border-git-border"
              >
                <Archive className="w-3.5 h-3.5" />
              </button>

              {stashMenuOpen && (
                <div
                  className="absolute right-0 mt-1.5 w-52 bg-git-panel border border-git-border rounded-lg shadow-xl p-1.5 z-50 text-xs space-y-1"
                  onMouseLeave={() => setStashMenuOpen(false)}
                >
                  <button
                    onClick={() => {
                      stashSave('WIP on ' + (repoInfo.current_branch || 'HEAD'));
                      setStashMenuOpen(false);
                    }}
                    disabled={totalChanges === 0}
                    className="w-full text-left px-2 py-1.5 rounded hover:bg-git-hover text-git-text flex items-center justify-between disabled:opacity-50"
                  >
                    <span>储藏工作区变动 (Stash)</span>
                    <span className="text-[10px] text-git-faint font-mono">+{totalChanges}</span>
                  </button>
                  <button
                    onClick={() => {
                      stashPop();
                      setStashMenuOpen(false);
                    }}
                    className="w-full text-left px-2 py-1.5 rounded hover:bg-git-hover text-git-text flex items-center justify-between"
                  >
                    <span>恢复最近储藏 (Pop)</span>
                    <span className="text-[10px] text-git-faint font-mono">
                      {stashes.length > 0 ? `${stashes.length}个` : '空'}
                    </span>
                  </button>
                </div>
              )}
            </div>
          </>
        )}

        {/* 刷新状态 */}
        <button
          onClick={() => refreshStatus()}
          disabled={loading || syncLoading}
          title="刷新仓库状态"
          className="p-1.5 rounded-md text-git-muted hover:text-git-text hover:bg-git-hover transition-colors disabled:opacity-50 ml-1"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${loading || syncLoading ? 'animate-spin' : ''}`} />
        </button>
      </div>
    </header>
  );
};
