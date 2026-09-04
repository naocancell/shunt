/**
 * 代码差异比对组件 (DiffViewer)
 * 渲染 Unified Diff，含文件头、Hunk 块折叠、双列行号、增删高亮及二进制占位提示
 */

import React, { useState } from 'react';
import {
  FileCode,
  Plus,
  Minus,
  Binary,
  Layers,
  ChevronDown,
  ChevronRight,
  Eye,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import type { DiffHunk } from '../../types/git';

export const DiffViewer: React.FC = () => {
  const {
    selectedFile,
    fileDiff,
    diffLoading,
    stageFiles,
    unstageFiles,
  } = useGitStore();

  // 记录各个 Hunk 的折叠状态（索引集合）
  const [collapsedHunks, setCollapsedHunks] = useState<Record<number, boolean>>({});

  const toggleHunk = (idx: number) => {
    setCollapsedHunks((prev) => ({
      ...prev,
      [idx]: !prev[idx],
    }));
  };

  // 空状态：未选中任何文件
  if (!selectedFile) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center bg-slate-950 text-slate-500 p-8 select-none">
        <Eye className="w-12 h-12 text-slate-700 mb-3" />
        <p className="text-sm font-medium text-slate-400">未选择任何文件</p>
        <p className="text-xs text-slate-600 mt-1">从左侧工作区列表中点击文件以检视修改差异</p>
      </div>
    );
  }

  // 加载中状态
  if (diffLoading) {
    return (
      <div className="flex-1 flex items-center justify-center bg-slate-950 text-slate-400">
        <div className="flex items-center gap-2 text-sm">
          <div className="w-4 h-4 border-2 border-sky-400 border-t-transparent rounded-full animate-spin"></div>
          <span>正在计算代码差异...</span>
        </div>
      </div>
    );
  }

  return (
    <div className="flex-1 flex flex-col h-full bg-slate-950 overflow-hidden">
      {/* 1. 文件级头部条 (Diff Header Bar) */}
      <div className="px-4 py-3 bg-slate-900/90 border-b border-slate-800 flex items-center justify-between shrink-0 select-none">
        <div className="flex items-center gap-3 min-w-0">
          <FileCode className="w-4 h-4 text-sky-400 shrink-0" />
          <div className="truncate">
            <span className="font-mono text-sm font-semibold text-slate-200 truncate">
              {selectedFile.path}
            </span>
            {selectedFile.old_path && (
              <span className="text-xs text-slate-500 font-mono ml-2">
                (原: {selectedFile.old_path})
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 font-mono text-xs">
            {fileDiff && (
              <>
                <span className="text-emerald-400 font-medium">+{fileDiff.additions}</span>
                <span className="text-rose-400 font-medium">-{fileDiff.deletions}</span>
              </>
            )}
            <span className={`text-[10px] px-1.5 py-0.5 rounded uppercase font-semibold ${
              selectedFile.is_staged
                ? 'bg-emerald-950 text-emerald-300 border border-emerald-800'
                : 'bg-amber-950 text-amber-300 border border-amber-800'
            }`}>
              {selectedFile.is_staged ? '已暂存 (Index vs HEAD)' : '工作区修改 (Worktree vs Index)'}
            </span>
          </div>
        </div>

        {/* 快捷 Stage / Unstage 按钮 */}
        <div className="flex items-center gap-2 shrink-0">
          {selectedFile.is_staged ? (
            <button
              onClick={() => unstageFiles([selectedFile.path])}
              className="px-2.5 py-1 text-xs bg-slate-800 hover:bg-slate-700 text-amber-300 rounded font-medium flex items-center gap-1 transition-colors border border-slate-700"
            >
              <Minus className="w-3.5 h-3.5" />
              <span>取消暂存</span>
            </button>
          ) : (
            <button
              onClick={() => stageFiles([selectedFile.path])}
              className="px-2.5 py-1 text-xs bg-emerald-700 hover:bg-emerald-600 text-white rounded font-medium flex items-center gap-1 transition-colors shadow-sm"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>暂存修改</span>
            </button>
          )}
        </div>
      </div>

      {/* 2. 二进制文件警告 */}
      {fileDiff?.is_binary ? (
        <div className="flex-1 flex flex-col items-center justify-center p-8 text-slate-400 select-none">
          <Binary className="w-16 h-16 text-slate-600 mb-3" />
          <h4 className="text-base font-medium text-slate-300">二进制文件已发生变更</h4>
          <p className="text-xs text-slate-500 mt-1 max-w-md text-center">
            Git 检测到此文件为二进制数据或包含空字节，无法生成纯文本行级差异对比。
          </p>
        </div>
      ) : (
        /* 3. Unified Diff 差异内容列表 */
        <div className="flex-1 overflow-auto font-mono text-xs leading-5">
          {fileDiff && fileDiff.hunks.length > 0 ? (
            fileDiff.hunks.map((hunk: DiffHunk, hunkIdx: number) => {
              const isCollapsed = !!collapsedHunks[hunkIdx];
              return (
                <div key={hunkIdx} className="border-b border-slate-800/60 last:border-b-0">
                  {/* Hunk 折叠标题条 */}
                  <div
                    onClick={() => toggleHunk(hunkIdx)}
                    className="flex items-center gap-2 px-3 py-1 bg-slate-900/60 hover:bg-slate-900 text-sky-400/80 cursor-pointer select-none border-y border-slate-800"
                  >
                    {isCollapsed ? (
                      <ChevronRight className="w-3.5 h-3.5 shrink-0" />
                    ) : (
                      <ChevronDown className="w-3.5 h-3.5 shrink-0" />
                    )}
                    <span className="font-semibold text-slate-300">{hunk.header}</span>
                    <span className="text-[10px] text-slate-500 font-sans ml-auto">
                      {hunk.lines.length} 行变动
                    </span>
                  </div>

                  {/* 行列表 */}
                  {!isCollapsed && (
                    <div className="divide-y divide-slate-900/40">
                      {hunk.lines.map((line, lineIdx) => {
                        const isAddition = line.line_type === 'ADDITION';
                        const isDeletion = line.line_type === 'DELETION';

                        let rowBg = 'hover:bg-slate-900/40';
                        let prefixColor = 'text-slate-600';
                        let textColor = 'text-slate-300';
                        let prefix = ' ';

                        if (isAddition) {
                          rowBg = 'bg-emerald-950/30 hover:bg-emerald-950/40 text-emerald-200';
                          prefixColor = 'text-emerald-400 font-bold';
                          textColor = 'text-emerald-200';
                          prefix = '+';
                        } else if (isDeletion) {
                          rowBg = 'bg-rose-950/30 hover:bg-rose-950/40 text-rose-200';
                          prefixColor = 'text-rose-400 font-bold';
                          textColor = 'text-rose-200 line-through opacity-80';
                          prefix = '-';
                        }

                        return (
                          <div key={lineIdx} className={`flex items-stretch ${rowBg}`}>
                            {/* 旧行号 */}
                            <span className="w-12 px-2 py-0.5 text-right text-slate-600 bg-slate-950/50 border-r border-slate-900 select-none shrink-0 font-mono">
                              {line.old_lineno ?? ''}
                            </span>
                            {/* 新行号 */}
                            <span className="w-12 px-2 py-0.5 text-right text-slate-600 bg-slate-950/50 border-r border-slate-800/80 select-none shrink-0 font-mono">
                              {line.new_lineno ?? ''}
                            </span>
                            {/* 行标记 (+ / - / 空) */}
                            <span className={`w-6 text-center select-none shrink-0 py-0.5 ${prefixColor}`}>
                              {prefix}
                            </span>
                            {/* 代码正文 (允许复制) */}
                            <pre className={`flex-1 px-2 py-0.5 whitespace-pre-wrap break-all select-text font-mono ${textColor}`}>
                              {line.content}
                            </pre>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })
          ) : (
            <div className="p-8 text-center text-slate-500 flex flex-col items-center gap-2">
              <Layers className="w-8 h-8 text-slate-700" />
              <span>该文件内容无任何修改或差异为空</span>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
