/**
 * 工作区文件变动面板 (StatusPanel)
 * 包含已暂存 (Staged)、未暂存 (Unstaged)、未跟踪 (Untracked) 三层折叠组及文件级与批量操作
 */

import React, { useState } from 'react';
import {
  CheckCircle2,
  AlertCircle,
  FileQuestion,
  Plus,
  Minus,
  RotateCcw,
  ChevronDown,
  ChevronRight,
  FileCode2,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import type { FileStatusItem, FileDeltaStatus } from '../../types/git';

export const StatusPanel: React.FC = () => {
  const {
    status,
    selectedFile,
    selectFile,
    stageFiles,
    unstageFiles,
    stageAll,
    unstageAll,
    discardChanges,
  } = useGitStore();

  const [stagedOpen, setStagedOpen] = useState(true);
  const [unstagedOpen, setUnstagedOpen] = useState(true);
  const [untrackedOpen, setUntrackedOpen] = useState(true);

  // 渲染状态代码标识徽章
  const renderStatusBadge = (deltaStatus: FileDeltaStatus) => {
    switch (deltaStatus) {
      case 'ADDED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-emerald-950/80 text-emerald-400 border border-emerald-800">A</span>;
      case 'DELETED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-rose-950/80 text-rose-400 border border-rose-800">D</span>;
      case 'MODIFIED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-amber-950/80 text-amber-400 border border-amber-800">M</span>;
      case 'RENAMED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-indigo-950/80 text-indigo-400 border border-indigo-800">R</span>;
      case 'CONFLICTED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-purple-950/80 text-purple-400 border border-purple-800">C</span>;
      case 'UNTRACKED':
      default:
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-slate-800 text-slate-400 border border-slate-700">U</span>;
    }
  };

  // 渲染单个文件条目
  const renderFileRow = (item: FileStatusItem) => {
    const isSelected = selectedFile?.path === item.path && selectedFile?.is_staged === item.is_staged;
    const parts = item.path.split('/');
    const fileName = parts.pop() || item.path;
    const dirPath = parts.join('/');

    return (
      <div
        key={`${item.path}-${item.is_staged ? 'staged' : 'unstaged'}`}
        onClick={() => selectFile(item)}
        className={`group flex items-center justify-between px-2.5 py-1.5 rounded text-xs cursor-pointer transition-colors ${
          isSelected
            ? 'bg-sky-950/80 border border-sky-800 text-white'
            : 'text-slate-300 hover:bg-slate-800/60 hover:text-white'
        }`}
      >
        <div className="flex items-center gap-2 truncate min-w-0 flex-1 mr-2">
          {renderStatusBadge(item.status)}
          <FileCode2 className="w-3.5 h-3.5 text-slate-400 shrink-0" />
          <span className="font-mono truncate font-medium">{fileName}</span>
          {dirPath && (
            <span className="text-[11px] text-slate-500 font-mono truncate hidden sm:inline">
              {dirPath}
            </span>
          )}
        </div>

        {/* 悬浮操作按钮组 */}
        <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
          {item.is_staged ? (
            <button
              onClick={(e) => {
                e.stopPropagation();
                unstageFiles([item.path]);
              }}
              title="取消暂存此文件"
              className="p-1 rounded text-slate-400 hover:text-amber-400 hover:bg-slate-700 transition-colors"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
          ) : (
            <>
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  stageFiles([item.path]);
                }}
                title="暂存此文件"
                className="p-1 rounded text-slate-400 hover:text-emerald-400 hover:bg-slate-700 transition-colors"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  if (window.confirm(`确定要丢弃对 ${fileName} 的所有更改吗？此操作无法撤销。`)) {
                    discardChanges([item.path]);
                  }
                }}
                title="丢弃工作区更改"
                className="p-1 rounded text-slate-400 hover:text-rose-400 hover:bg-slate-700 transition-colors"
              >
                <RotateCcw className="w-3.5 h-3.5" />
              </button>
            </>
          )}
        </div>
      </div>
    );
  };

  return (
    <div className="w-80 min-w-[260px] max-w-[360px] bg-slate-900 border-r border-slate-800 flex flex-col h-full select-none">
      {/* 顶部总览 */}
      <div className="px-3 py-2.5 border-b border-slate-800 flex items-center justify-between bg-slate-900/60">
        <span className="text-xs font-semibold text-slate-200">工作区变动</span>
        <div className="flex items-center gap-1.5 text-xs">
          <span className="text-emerald-400 font-mono font-semibold">+{status.staged.length}</span>
          <span className="text-slate-600">/</span>
          <span className="text-amber-400 font-mono font-semibold">
            {status.unstaged.length + status.untracked.length}
          </span>
        </div>
      </div>

      <div className="flex-1 overflow-y-auto p-2 space-y-2">
        {/* 1. 已暂存区 (Staged Changes) */}
        <div className="rounded-md border border-slate-800 bg-slate-950/40 overflow-hidden">
          <div className="flex items-center justify-between px-2.5 py-1.5 bg-slate-800/40 text-xs font-medium text-slate-200">
            <button
              onClick={() => setStagedOpen(!stagedOpen)}
              className="flex items-center gap-1.5 hover:text-white transition-colors"
            >
              {stagedOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
              <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
              <span>已暂存变更</span>
              <span className="text-[10px] font-mono px-1.5 py-0.2 rounded-full bg-emerald-950 text-emerald-300 border border-emerald-800">
                {status.staged.length}
              </span>
            </button>

            {status.staged.length > 0 && (
              <button
                onClick={() => unstageAll()}
                title="撤销全部暂存"
                className="text-[11px] text-slate-400 hover:text-amber-300 hover:bg-slate-700/60 px-1.5 py-0.5 rounded transition-colors flex items-center gap-1"
              >
                <Minus className="w-3 h-3" />
                <span>全部取消</span>
              </button>
            )}
          </div>

          {stagedOpen && (
            <div className="p-1 space-y-0.5">
              {status.staged.map(renderFileRow)}
              {status.staged.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">暂存区为空</div>
              )}
            </div>
          )}
        </div>

        {/* 2. 未暂存变动 (Unstaged Changes) */}
        <div className="rounded-md border border-slate-800 bg-slate-950/40 overflow-hidden">
          <div className="flex items-center justify-between px-2.5 py-1.5 bg-slate-800/40 text-xs font-medium text-slate-200">
            <button
              onClick={() => setUnstagedOpen(!unstagedOpen)}
              className="flex items-center gap-1.5 hover:text-white transition-colors"
            >
              {unstagedOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
              <AlertCircle className="w-3.5 h-3.5 text-amber-400" />
              <span>未暂存更改</span>
              <span className="text-[10px] font-mono px-1.5 py-0.2 rounded-full bg-amber-950 text-amber-300 border border-amber-800">
                {status.unstaged.length}
              </span>
            </button>

            {status.unstaged.length > 0 && (
              <div className="flex items-center gap-1">
                <button
                  onClick={() => stageFiles(status.unstaged.map((f) => f.path))}
                  title="暂存全部未暂存文件"
                  className="text-[11px] text-slate-400 hover:text-emerald-300 hover:bg-slate-700/60 px-1.5 py-0.5 rounded transition-colors flex items-center gap-1"
                >
                  <Plus className="w-3 h-3" />
                  <span>全部暂存</span>
                </button>
                <button
                  onClick={() => {
                    if (window.confirm('确定要丢弃全部未暂存的更改吗？')) {
                      discardChanges(status.unstaged.map((f) => f.path));
                    }
                  }}
                  title="丢弃全部未暂存更改"
                  className="text-[11px] text-slate-400 hover:text-rose-400 hover:bg-slate-700/60 px-1.5 py-0.5 rounded transition-colors"
                >
                  <RotateCcw className="w-3 h-3" />
                </button>
              </div>
            )}
          </div>

          {unstagedOpen && (
            <div className="p-1 space-y-0.5">
              {status.unstaged.map(renderFileRow)}
              {status.unstaged.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">没有未暂存修改</div>
              )}
            </div>
          )}
        </div>

        {/* 3. 未跟踪文件 (Untracked Files) */}
        <div className="rounded-md border border-slate-800 bg-slate-950/40 overflow-hidden">
          <div className="flex items-center justify-between px-2.5 py-1.5 bg-slate-800/40 text-xs font-medium text-slate-200">
            <button
              onClick={() => setUntrackedOpen(!untrackedOpen)}
              className="flex items-center gap-1.5 hover:text-white transition-colors"
            >
              {untrackedOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
              <FileQuestion className="w-3.5 h-3.5 text-slate-400" />
              <span>未跟踪文件</span>
              <span className="text-[10px] font-mono px-1.5 py-0.2 rounded-full bg-slate-800 text-slate-300 border border-slate-700">
                {status.untracked.length}
              </span>
            </button>

            {status.untracked.length > 0 && (
              <button
                onClick={() => stageFiles(status.untracked.map((f) => f.path))}
                title="暂存全部未跟踪文件"
                className="text-[11px] text-slate-400 hover:text-emerald-300 hover:bg-slate-700/60 px-1.5 py-0.5 rounded transition-colors flex items-center gap-1"
              >
                <Plus className="w-3 h-3" />
                <span>全部添加</span>
              </button>
            )}
          </div>

          {untrackedOpen && (
            <div className="p-1 space-y-0.5">
              {status.untracked.map(renderFileRow)}
              {status.untracked.length === 0 && (
                <div className="px-3 py-2 text-[11px] text-slate-500 italic">没有未跟踪的新文件</div>
              )}
            </div>
          )}
        </div>

        {/* 工作区整体清洁度提示 */}
        {status.is_clean && (
          <div className="p-4 text-center text-xs text-slate-500 flex flex-col items-center gap-2">
            <CheckCircle2 className="w-8 h-8 text-emerald-500/40" />
            <span>工作区整洁，暂无任何代码变动</span>
          </div>
        )}
      </div>

      {/* 底部一键全部暂存大按钮 */}
      {(status.unstaged.length > 0 || status.untracked.length > 0) && (
        <div className="p-2.5 border-t border-slate-800 bg-slate-900/80">
          <button
            onClick={() => stageAll()}
            className="w-full py-1.5 px-3 bg-emerald-700 hover:bg-emerald-600 text-white rounded text-xs font-semibold flex items-center justify-center gap-1.5 shadow-sm transition-colors"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>全部暂存 ({status.unstaged.length + status.untracked.length} 个文件)</span>
          </button>
        </div>
      )}
    </div>
  );
};
