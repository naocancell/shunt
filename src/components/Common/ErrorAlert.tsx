/**
 * 全局错误通知条组件 (ErrorAlert)
 * 捕获展示 GitError（如 INDEX_LOCKED, EMPTY_INDEX, INVALID_GIT_REPO 等），支持关闭
 */

import React from 'react';
import { AlertCircle, X } from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const ErrorAlert: React.FC = () => {
  const { error, clearError } = useGitStore();

  if (!error) return null;

  return (
    <div className="bg-git-deletedBg border-b border-git-deleted/40 text-git-text px-4 py-2 flex items-center justify-between z-30 shrink-0 text-xs">
      <div className="flex items-center gap-2 min-w-0">
        <AlertCircle className="w-4 h-4 text-git-deleted shrink-0" />
        <div className="truncate">
          <span className="font-semibold mr-1.5 font-mono text-[11px] text-git-deleted">
            {error.code}
          </span>
          <span>{error.message}</span>
          {error.details && (
            <span className="text-git-muted font-mono text-[10px] ml-2">
              ({error.details})
            </span>
          )}
        </div>
      </div>
      <button
        onClick={clearError}
        className="p-1 rounded hover:bg-git-deleted/20 text-git-muted hover:text-git-text transition-colors shrink-0"
        title="关闭"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};
