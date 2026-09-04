/**
 * 高危操作二次确认模态对话框 (ConfirmModal)
 * 专用于“丢弃更改”、“删除文件”等不可逆破坏性操作，防止用户误触
 */

import React, { useEffect, useRef } from 'react';
import { AlertTriangle, X, FileWarning } from 'lucide-react';

export interface ConfirmModalProps {
  isOpen: boolean;
  title: string;
  description: string;
  fileList?: string[];
  confirmText?: string;
  cancelText?: string;
  isDestructive?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export const ConfirmModal: React.FC<ConfirmModalProps> = ({
  isOpen,
  title,
  description,
  fileList = [],
  confirmText = '确认永久丢弃',
  cancelText = '取消',
  isDestructive = true,
  onConfirm,
  onCancel,
}) => {
  const cancelBtnRef = useRef<HTMLButtonElement>(null);

  // 弹窗打开时自动聚焦到“取消”按钮，防止误按 Enter 触发破坏性操作
  useEffect(() => {
    if (isOpen) {
      const timer = setTimeout(() => {
        cancelBtnRef.current?.focus();
      }, 50);
      return () => clearTimeout(timer);
    }
  }, [isOpen]);

  // 监听 Esc 键关闭
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && isOpen) {
        onCancel();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, onCancel]);

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/65 backdrop-blur-sm select-none animate-in fade-in duration-150">
      <div
        className="w-full max-w-md bg-git-panel border border-git-border rounded-lg shadow-2xl overflow-hidden flex flex-col scale-in-95 transition-transform"
        onClick={(e) => e.stopPropagation()}
      >
        {/* 标题栏 */}
        <div className="px-5 py-4 border-b border-git-border flex items-center justify-between bg-git-overlay">
          <div className="flex items-center gap-3">
            {isDestructive ? (
              <div className="w-8 h-8 rounded-full bg-git-deletedBg flex items-center justify-center text-git-deleted shrink-0 border border-git-deleted/30">
                <AlertTriangle className="w-4 h-4" />
              </div>
            ) : (
              <div className="w-8 h-8 rounded-full bg-git-select flex items-center justify-center text-git-accent shrink-0">
                <FileWarning className="w-4 h-4" />
              </div>
            )}
            <h3 className="text-sm font-semibold text-git-text">{title}</h3>
          </div>
          <button
            onClick={onCancel}
            className="p-1 text-git-muted hover:text-git-text rounded-md hover:bg-git-hover transition-colors"
            title="关闭 (Esc)"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* 提示正文 */}
        <div className="p-5 space-y-3.5 text-sm leading-relaxed text-git-muted">
          <p className="leading-relaxed text-git-text font-medium">
            {description}
          </p>

          <div className="p-2.5 rounded bg-git-deletedBg/40 border border-git-deleted/20 text-git-deleted text-xs leading-relaxed flex items-start gap-2">
            <AlertTriangle className="w-3.5 h-3.5 mt-0.5 shrink-0" />
            <span>
              警告：丢弃后，未暂存的修改将从本地物理磁盘直接抹除或回滚，<strong>不可通过 Git 历史找回</strong>。
            </span>
          </div>

          {/* 受影响文件清单预览 */}
          {fileList.length > 0 && (
            <div className="space-y-1.5 pt-1">
              <div className="text-xs font-medium text-git-faint uppercase tracking-wider flex justify-between">
                <span>受影响文件</span>
                <span>共 {fileList.length} 个</span>
              </div>
              <div className="max-h-36 overflow-y-auto border border-git-borderMuted rounded bg-git-bg/80 p-2 font-mono text-xs text-git-text space-y-1 divide-y divide-git-borderMuted/30">
                {fileList.map((file) => (
                  <div key={file} className="truncate pt-1 first:pt-0" title={file}>
                    {file}
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* 操作按钮组 */}
        <div className="px-5 py-3.5 bg-git-overlay border-t border-git-border flex items-center justify-end gap-2.5">
          <button
            ref={cancelBtnRef}
            onClick={onCancel}
            className="px-4 py-2 text-sm font-medium text-git-text bg-git-panel border border-git-border hover:bg-git-hover rounded-md transition-colors focus:ring-2 focus:ring-git-accent outline-none"
          >
            {cancelText}
          </button>
          <button
            onClick={onConfirm}
            className={`px-4 py-2 text-sm font-semibold rounded-md transition-colors shadow-sm focus:ring-2 outline-none ${
              isDestructive
                ? 'bg-red-600 hover:bg-red-700 text-white focus:ring-red-500'
                : 'bg-git-primary hover:bg-git-primaryHover text-white focus:ring-git-primary'
            }`}
          >
            {confirmText}
          </button>
        </div>
      </div>
    </div>
  );
};
