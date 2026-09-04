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
      <div className="flex-1 flex flex-col items-center justify-center bg-git-bg p-8 select-none">
        <Eye className="w-10 h-10 text-git-faint mb-3" />
        <p className="text-sm text-git-muted">未选择文件</p>
        <p className="text-[13px] text-git-faint mt-1">从左侧列表点击文件以查看差异</p>
      </div>
    );
  }

  // 加载中状态
  if (diffLoading) {
    return (
      <div className="flex-1 flex items-center justify-center bg-git-bg text-git-muted">
        <div className="flex items-center gap-2 text-sm">
          <div className="w-4 h-4 border-2 border-git-accent border-t-transparent rounded-full animate-spin"></div>
          <span>正在计算差异…</span>
        </div>
      </div>
    );
  }

  return (
    <div className="flex-1 flex flex-col h-full bg-git-bg overflow-hidden">
      {/* 文件级头部条 */}
      <div className="px-4 py-2.5 bg-git-panel border-b border-git-border flex items-center justify-between shrink-0 select-none">
        <div className="flex items-center gap-2.5 min-w-0">
          <FileCode className="w-4 h-4 text-git-faint shrink-0" />
          <div className="truncate">
            <span className="font-mono text-[13px] text-git-text truncate">
              {selectedFile.path}
            </span>
            {selectedFile.old_path && (
              <span className="text-[13px] text-git-faint font-mono ml-2">
                ← {selectedFile.old_path}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 font-mono text-[13px] shrink-0">
            {fileDiff && (
              <>
                <span className="text-git-added">+{fileDiff.additions}</span>
                <span className="text-git-deleted">-{fileDiff.deletions}</span>
              </>
            )}
            <span className={`text-xs font-sans px-1.5 py-px rounded ${
              selectedFile.is_staged
                ? 'bg-git-addedBg text-git-added'
                : 'bg-git-modifiedBg text-git-modified'
            }`}>
              {selectedFile.is_staged ? '已暂存' : '工作区'}
            </span>
          </div>
        </div>

        {/* 快捷 Stage / Unstage 按钮 */}
        <div className="flex items-center gap-2 shrink-0">
          {selectedFile.is_staged ? (
            <button
              onClick={() => unstageFiles([selectedFile.path])}
              className="px-3 py-1.5 text-[13px] bg-git-hover hover:bg-git-active text-git-text rounded-md font-medium flex items-center gap-1.5 transition-colors border border-git-border"
            >
              <Minus className="w-4 h-4" />
              取消暂存
            </button>
          ) : (
            <button
              onClick={() => stageFiles([selectedFile.path])}
              className="px-3 py-1.5 text-[13px] bg-git-primary hover:bg-git-primaryHover text-white rounded-md font-medium flex items-center gap-1.5 transition-colors"
            >
              <Plus className="w-4 h-4" />
              暂存
            </button>
          )}
        </div>
      </div>

      {/* 二进制文件提示 */}
      {fileDiff?.is_binary ? (
        <div className="flex-1 flex flex-col items-center justify-center p-8 select-none">
          <Binary className="w-12 h-12 text-git-faint mb-3" />
          <h4 className="text-sm font-medium text-git-text">二进制文件已变更</h4>
          <p className="text-[13px] text-git-muted mt-1 max-w-md text-center">
            该文件为二进制数据，无法生成行级文本差异。
          </p>
        </div>
      ) : (
        /* Unified Diff 差异内容列表 */
        <div className="flex-1 overflow-auto font-mono text-sm leading-6">
          {fileDiff && fileDiff.hunks.length > 0 ? (
            fileDiff.hunks.map((hunk: DiffHunk, hunkIdx: number) => {
              const isCollapsed = !!collapsedHunks[hunkIdx];
              return (
                <div key={hunkIdx}>
                  {/* Hunk 折叠标题条 */}
                  <div
                    onClick={() => toggleHunk(hunkIdx)}
                    className="flex items-center gap-2 px-3 py-1 bg-git-panel hover:bg-git-hover text-git-accent cursor-pointer select-none border-y border-git-borderMuted"
                  >
                    {isCollapsed ? (
                      <ChevronRight className="w-4 h-4 shrink-0 text-git-faint" />
                    ) : (
                      <ChevronDown className="w-4 h-4 shrink-0 text-git-faint" />
                    )}
                    <span className="text-git-muted">{hunk.header}</span>
                    <span className="text-xs text-git-faint font-sans ml-auto">
                      {hunk.lines.length} 行
                    </span>
                  </div>

                  {/* 行列表 */}
                  {!isCollapsed && (
                    <div>
                      {hunk.lines.map((line, lineIdx) => {
                        const isAddition = line.line_type === 'ADDITION';
                        const isDeletion = line.line_type === 'DELETION';

                        let rowBg = 'hover:bg-git-hover/50';
                        let prefixColor = 'text-git-faint';
                        let textColor = 'text-git-text';
                        let prefix = ' ';

                        if (isAddition) {
                          rowBg = 'bg-git-addedBg hover:bg-git-addedBgEm';
                          prefixColor = 'text-git-added';
                          prefix = '+';
                        } else if (isDeletion) {
                          rowBg = 'bg-git-deletedBg hover:bg-git-deletedBgEm';
                          prefixColor = 'text-git-deleted';
                          prefix = '-';
                        }

                        return (
                          <div key={lineIdx} className={`flex items-stretch ${rowBg}`}>
                            {/* 旧行号 */}
                            <span className="w-12 px-2 py-0.5 text-right text-git-faint/70 select-none shrink-0 font-mono">
                              {line.old_lineno ?? ''}
                            </span>
                            {/* 新行号 */}
                            <span className="w-12 px-2 py-0.5 text-right text-git-faint/70 border-r border-git-borderMuted select-none shrink-0 font-mono">
                              {line.new_lineno ?? ''}
                            </span>
                            {/* 行标记 (+ / - / 空) */}
                            <span className={`w-5 text-center select-none shrink-0 py-0.5 ${prefixColor}`}>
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
            <div className="p-8 text-center text-git-faint flex flex-col items-center gap-2">
              <span className="text-[13px]">该文件没有可显示的差异</span>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
