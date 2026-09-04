/**
 * 顶部导航栏组件 (Header)
 * 承载品牌 Logo、视图模式切换（工作区变动 vs 提交拓扑图谱）及全局状态指示
 */

import React from 'react';
import {
  GitPullRequest,
  History,
  FolderGit2,
  RefreshCw,
  CheckCircle2,
  AlertTriangle,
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

  return (
    <header className="h-12 bg-slate-900 border-b border-slate-800 px-4 flex items-center justify-between shrink-0 select-none z-10">
      {/* 左侧 Logo */}
      <div className="flex items-center gap-2.5">
        <div className="w-7 h-7 rounded-lg bg-sky-600 flex items-center justify-center shadow-md shadow-sky-600/20">
          <FolderGit2 className="w-4 h-4 text-white" />
        </div>
        <div>
          <span className="font-bold text-sm text-white tracking-wide">my-git</span>
          <span className="text-[10px] text-sky-400 font-mono ml-1.5 px-1 py-0.2 bg-sky-950/60 rounded border border-sky-800/40">
            v0.1.0
          </span>
        </div>
      </div>

      {/* 中间视图切换 Tab (工作区变动 vs 提交图谱) */}
      <div className="flex items-center p-1 bg-slate-950 rounded-lg border border-slate-800">
        <button
          onClick={() => setActiveView('changes')}
          className={`px-3 py-1 text-xs font-medium rounded-md flex items-center gap-1.5 transition-all ${
            activeView === 'changes'
              ? 'bg-sky-600 text-white shadow-sm'
              : 'text-slate-400 hover:text-slate-200 hover:bg-slate-900/60'
          }`}
        >
          <GitPullRequest className="w-3.5 h-3.5" />
          <span>工作区变动</span>
          {totalChanges > 0 && (
            <span
              className={`text-[10px] font-mono px-1.5 py-0.2 rounded-full ${
                activeView === 'changes'
                  ? 'bg-sky-800 text-sky-100'
                  : 'bg-slate-800 text-slate-300'
              }`}
            >
              {totalChanges}
            </span>
          )}
        </button>

        <button
          onClick={() => setActiveView('history')}
          className={`px-3 py-1 text-xs font-medium rounded-md flex items-center gap-1.5 transition-all ${
            activeView === 'history'
              ? 'bg-sky-600 text-white shadow-sm'
              : 'text-slate-400 hover:text-slate-200 hover:bg-slate-900/60'
          }`}
        >
          <History className="w-3.5 h-3.5" />
          <span>提交图谱 (60fps)</span>
        </button>
      </div>

      {/* 右侧仓库状态与一键刷新 */}
      <div className="flex items-center gap-3">
        {repoInfo && (
          <div className="flex items-center gap-1.5 text-xs">
            {status.is_clean ? (
              <div className="flex items-center gap-1 text-emerald-400 font-medium">
                <CheckCircle2 className="w-3.5 h-3.5" />
                <span>工作区整洁</span>
              </div>
            ) : (
              <div className="flex items-center gap-1 text-amber-400 font-medium">
                <AlertTriangle className="w-3.5 h-3.5" />
                <span>有未提交变动 ({totalChanges})</span>
              </div>
            )}
          </div>
        )}

        <button
          onClick={() => refreshStatus()}
          disabled={loading}
          title="刷新全部状态"
          className="p-1.5 rounded-md text-slate-400 hover:text-white hover:bg-slate-800 transition-colors disabled:opacity-50"
        >
          <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin text-sky-400' : ''}`} />
        </button>
      </div>
    </header>
  );
};
