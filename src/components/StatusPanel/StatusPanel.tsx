/**
 * 工作区文件变动面板 (StatusPanel)
 * 包含已暂存 (Staged)、未暂存 (Unstaged)、未跟踪 (Untracked) 三层折叠组及文件级与批量操作
 * 配备安全二次确认模态对话框，彻底杜绝破坏性“丢弃更改”的误触
 */

import React, { useState } from 'react';
import {
  Plus,
  Minus,
  RotateCcw,
  ChevronDown,
  ChevronRight,
  FileCode2,
  CheckCircle2,
  Trash2,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import type { FileStatusItem, FileDeltaStatus } from '../../types/git';
import { ConfirmModal } from '../Common/ConfirmModal';

// 状态码 → 配色映射
const STATUS_STYLES: Record<string, { label: string; className: string }> = {
  ADDED: { label: 'A', className: 'text-git-added' },
  DELETED: { label: 'D', className: 'text-git-deleted' },
  MODIFIED: { label: 'M', className: 'text-git-modified' },
  RENAMED: { label: 'R', className: 'text-git-renamed' },
  CONFLICTED: { label: 'C', className: 'text-git-renamed' },
  UNTRACKED: { label: 'U', className: 'text-git-muted' },
};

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

  // 二次确认对话框状态
  const [confirmState, setConfirmState] = useState<{
    isOpen: boolean;
    title: string;
    description: string;
    paths: string[];
  }>({
    isOpen: false,
    title: '',
    description: '',
    paths: [],
  });

  // 唤起丢弃确认弹窗
  const promptDiscard = (title: string, description: string, paths: string[]) => {
    if (paths.length === 0) return;
    setConfirmState({
      isOpen: true,
      title,
      description,
      paths,
    });
  };

  // 执行真正的丢弃逻辑
  const handleConfirmDiscard = () => {
    if (confirmState.paths.length > 0) {
      discardChanges(confirmState.paths);
    }
    setConfirmState((prev) => ({ ...prev, isOpen: false }));
  };

  // 渲染状态代码标识（单字母，VS Code 风格）
  const renderStatusBadge = (deltaStatus: FileDeltaStatus) => {
    const style = STATUS_STYLES[deltaStatus] ?? STATUS_STYLES.UNTRACKED;
    return (
      <span className={`w-3.5 text-right text-[11px] font-semibold font-mono shrink-0 ${style.className}`}>
        {style.label}
      </span>
    );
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
        className={`group flex items-center justify-between px-2.5 py-1 text-xs cursor-pointer transition-colors ${
          isSelected
            ? 'bg-git-select text-git-text'
            : 'text-git-muted hover:bg-git-hover hover:text-git-text'
        }`}
      >
        <div className="flex items-center gap-1.5 truncate min-w-0 flex-1 mr-2">
          <FileCode2 className="w-3.5 h-3.5 text-git-faint shrink-0" />
          <span className="truncate">{fileName}</span>
          {dirPath && (
            <span className="text-[10px] text-git-faint font-mono truncate">
              {dirPath}
            </span>
          )}
          {renderStatusBadge(item.status)}
        </div>

        {/* 悬浮操作按钮组 */}
        <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
          {item.is_staged ? (
            <button
              onClick={(e) => {
                e.stopPropagation();
                unstageFiles([item.path]);
              }}
              title="取消暂存"
              className="p-1 rounded text-git-muted hover:text-git-modified hover:bg-git-active transition-colors"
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
                className="p-1 rounded text-git-muted hover:text-git-added hover:bg-git-active transition-colors"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  promptDiscard(
                    `丢弃文件更改？`,
                    `确定要丢弃对 "${fileName}" 的所有更改吗？工作区修改将被撤销。`,
                    [item.path]
                  );
                }}
                title="丢弃更改"
                className="p-1 rounded text-git-muted hover:text-git-deleted hover:bg-git-deletedBg transition-colors"
              >
                <RotateCcw className="w-3.5 h-3.5" />
              </button>
            </>
          )}
        </div>
      </div>
    );
  };

  // 分组容器
  const renderGroup = (
    title: string,
    count: number,
    countClass: string,
    open: boolean,
    setOpen: (v: boolean) => void,
    items: FileStatusItem[],
    emptyText: string,
    actions?: React.ReactNode
  ) => (
    <div>
      <div className="flex items-center justify-between px-2 py-1">
        <button
          onClick={() => setOpen(!open)}
          className="flex items-center gap-1 text-[11px] font-semibold uppercase tracking-wider text-git-muted hover:text-git-text transition-colors"
        >
          {open ? (
            <ChevronDown className="w-3.5 h-3.5" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5" />
          )}
          <span>{title}</span>
          <span className={`font-mono normal-case ${countClass}`}>{count}</span>
        </button>
        {count > 0 && actions}
      </div>

      {open && (
        <div className="space-y-px">
          {items.map(renderFileRow)}
          {items.length === 0 && (
            <div className="px-3 py-1.5 text-[11px] text-git-faint">{emptyText}</div>
          )}
        </div>
      )}
    </div>
  );

  const groupActionClass =
    'text-[11px] text-git-muted hover:text-git-text hover:bg-git-hover px-1.5 py-0.5 rounded transition-colors flex items-center gap-1';

  return (
    <>
      <div className="w-80 min-w-[260px] max-w-[360px] bg-git-panel border-r border-git-border flex flex-col h-full select-none">
        {/* 顶部总览 */}
        <div className="px-3 py-2.5 border-b border-git-border flex items-center justify-between">
          <span className="text-xs font-semibold text-git-text">变动</span>
          <div className="flex items-center gap-1 text-[11px] font-mono">
            <span className="text-git-added">+{status.staged.length}</span>
            <span className="text-git-faint">/</span>
            <span className="text-git-modified">
              {status.unstaged.length + status.untracked.length}
            </span>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto py-1.5 space-y-2">
          {/* 已暂存分组 */}
          {renderGroup(
            '已暂存',
            status.staged.length,
            'text-git-added',
            stagedOpen,
            setStagedOpen,
            status.staged,
            '暂存区为空',
            <button onClick={() => unstageAll()} title="撤销全部暂存" className={groupActionClass}>
              <Minus className="w-3 h-3" />
              全部取消
            </button>
          )}

          {/* 未暂存分组 */}
          {renderGroup(
            '未暂存',
            status.unstaged.length,
            'text-git-modified',
            unstagedOpen,
            setUnstagedOpen,
            status.unstaged,
            '没有未暂存修改',
            <div className="flex items-center gap-1">
              <button
                onClick={() => stageFiles(status.unstaged.map((f) => f.path))}
                title="暂存未暂存的全部修改"
                className={groupActionClass}
              >
                <Plus className="w-3 h-3" />
                全部暂存
              </button>
              <button
                onClick={() =>
                  promptDiscard(
                    '丢弃全部未暂存更改？',
                    `确定要丢弃所有未暂存的更改吗？此操作将永久丢弃 ${status.unstaged.length} 个文件的所有未暂存修改，且不可撤销！`,
                    status.unstaged.map((f) => f.path)
                  )
                }
                title="丢弃全部未暂存的更改（需要二次确认）"
                className="text-[11px] text-git-muted hover:text-git-deleted hover:bg-git-deletedBg px-1.5 py-0.5 rounded transition-colors flex items-center gap-0.5 border border-transparent hover:border-git-deleted/30"
              >
                <RotateCcw className="w-3 h-3" />
                丢弃全部
              </button>
            </div>
          )}

          {/* 未跟踪分组 */}
          {renderGroup(
            '未跟踪',
            status.untracked.length,
            'text-git-muted',
            untrackedOpen,
            setUntrackedOpen,
            status.untracked,
            '没有未跟踪的新文件',
            <div className="flex items-center gap-1">
              <button
                onClick={() => stageFiles(status.untracked.map((f) => f.path))}
                title="暂存全部未跟踪文件"
                className={groupActionClass}
              >
                <Plus className="w-3 h-3" />
                全部添加
              </button>
              <button
                onClick={() =>
                  promptDiscard(
                    '删除所有未跟踪文件？',
                    `确定要永久删除 ${status.untracked.length} 个未跟踪的新文件吗？这些新文件将被直接从磁盘删除，无法撤销！`,
                    status.untracked.map((f) => f.path)
                  )
                }
                title="删除所有未跟踪新文件（需要二次确认）"
                className="text-[11px] text-git-muted hover:text-git-deleted hover:bg-git-deletedBg px-1.5 py-0.5 rounded transition-colors flex items-center gap-0.5 border border-transparent hover:border-git-deleted/30"
              >
                <Trash2 className="w-3 h-3" />
                全部清理
              </button>
            </div>
          )}

          {/* 工作区整洁提示 */}
          {status.is_clean && (
            <div className="p-6 text-center text-xs text-git-faint flex flex-col items-center gap-2">
              <CheckCircle2 className="w-7 h-7 text-git-added/50" />
              <span>工作区整洁，没有变动</span>
            </div>
          )}
        </div>

        {/* 底部一键全部暂存 */}
        {(status.unstaged.length > 0 || status.untracked.length > 0) && (
          <div className="p-2.5 border-t border-git-border">
            <button
              onClick={() => stageAll()}
              className="w-full py-1.5 px-3 bg-git-primary hover:bg-git-primaryHover text-white rounded-md text-xs font-semibold flex items-center justify-center gap-1.5 transition-colors shadow-sm"
            >
              <Plus className="w-3.5 h-3.5" />
              全部暂存（{status.unstaged.length + status.untracked.length} 个文件）
            </button>
          </div>
        )}
      </div>

      {/* 破坏性操作高危二次确认对话框 */}
      <ConfirmModal
        isOpen={confirmState.isOpen}
        title={confirmState.title}
        description={confirmState.description}
        fileList={confirmState.paths}
        confirmText="确认永久丢弃"
        cancelText="取消"
        isDestructive={true}
        onConfirm={handleConfirmDiscard}
        onCancel={() => setConfirmState((prev) => ({ ...prev, isOpen: false }))}
      />
    </>
  );
};
