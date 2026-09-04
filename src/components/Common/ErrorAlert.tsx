/**
 * 全局错误与报警通知条组件 (ErrorAlert)
 * 捕获展示 GitError（如 INDEX_LOCKED, EMPTY_INDEX, INVALID_GIT_REPO 等），支持一键排查关闭
 */

import React from 'react';
import { AlertCircle, X } from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const ErrorAlert: React.FC = () => {
  const { error, clearError } = useGitStore();

  if (!error) return null;

  return (
    <div className="bg-rose-950/90 border-b border-rose-800 text-rose-200 px-4 py-2 flex items-center justify-between z-30 shrink-0 text-xs shadow-md">
      <div className="flex items-center gap-2">
        <AlertCircle className="w-4 h-4 text-rose-400 shrink-0" />
        <div>
          <span className="font-bold mr-1.5 uppercase font-mono text-[11px] text-rose-300">
            [{error.code}]
          </span>
          <span>{error.message}</span>
          {error.details && (
            <span className="text-rose-400/80 font-mono text-[10px] ml-2">
              ({error.details})
            </span>
          )}
        </div>
      </div>
      <button
        onClick={clearError}
        className="p-1 rounded hover:bg-rose-900/60 text-rose-400 hover:text-rose-200 transition-colors"
        title="关闭通知"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};
