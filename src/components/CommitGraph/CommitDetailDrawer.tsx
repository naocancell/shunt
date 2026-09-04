/**
 * 提交详情检视抽屉 (CommitDetailDrawer)
 * 呈现选中 Commit 的完整 SHA、作者/提交者信息、父节点列表、提交正文及改动文件列表
 */

import React from 'react';
import {
  X,
  GitCommit,
  User,
  Calendar,
  GitFork,
  FileCode2,
  Copy,
  Check,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import type { FileDeltaStatus } from '../../types/git';

interface Props {
  onClose: () => void;
}

export const CommitDetailDrawer: React.FC<Props> = ({ onClose }) => {
  const { selectedCommit, commitDetail, detailLoading } = useGitStore();
  const [copiedSha, setCopiedSha] = React.useState(false);

  if (!selectedCommit) return null;

  const handleCopySha = () => {
    navigator.clipboard.writeText(selectedCommit.sha);
    setCopiedSha(true);
    setTimeout(() => setCopiedSha(false), 1500);
  };

  const formatDate = (timestamp: number) => {
    const date = new Date(timestamp * 1000);
    return date.toLocaleString('zh-CN', { hour12: false });
  };

  const renderFileBadge = (status: FileDeltaStatus) => {
    switch (status) {
      case 'ADDED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-emerald-950/80 text-emerald-400 border border-emerald-800">A</span>;
      case 'DELETED':
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-rose-950/80 text-rose-400 border border-rose-800">D</span>;
      case 'MODIFIED':
      default:
        return <span className="text-[10px] font-bold px-1.5 py-0.5 rounded bg-amber-950/80 text-amber-400 border border-amber-800">M</span>;
    }
  };

  return (
    <div className="w-96 min-w-[320px] max-w-[420px] bg-slate-900 border-l border-slate-800 flex flex-col h-full z-20 shadow-2xl">
      {/* 头部条 */}
      <div className="px-4 py-3 border-b border-slate-800 flex items-center justify-between bg-slate-900/90">
        <div className="flex items-center gap-2">
          <GitCommit className="w-4 h-4 text-sky-400" />
          <span className="text-sm font-semibold text-slate-200">提交详情</span>
        </div>
        <button
          onClick={onClose}
          className="p-1 rounded text-slate-400 hover:text-white hover:bg-slate-800 transition-colors"
          title="关闭抽屉"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* 详细内容区 */}
      <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs font-mono">
        {/* SHA */}
        <div className="bg-slate-950 p-2.5 rounded border border-slate-800 space-y-1.5">
          <div className="flex items-center justify-between text-slate-400 text-[11px]">
            <span>提交 SHA</span>
            <button
              onClick={handleCopySha}
              className="flex items-center gap-1 text-sky-400 hover:text-sky-300 transition-colors"
            >
              {copiedSha ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
              <span>{copiedSha ? '已复制' : '复制'}</span>
            </button>
          </div>
          <div className="text-slate-200 break-all text-[11px] select-text">
            {selectedCommit.sha}
          </div>
        </div>

        {/* 作者与时间 */}
        <div className="space-y-2 text-slate-300">
          <div className="flex items-center gap-2">
            <User className="w-3.5 h-3.5 text-slate-500 shrink-0" />
            <span className="text-slate-400">作者:</span>
            <span className="text-slate-200 font-semibold">{selectedCommit.author_name}</span>
            <span className="text-slate-500 text-[11px]">&lt;{selectedCommit.author_email}&gt;</span>
          </div>
          <div className="flex items-center gap-2">
            <Calendar className="w-3.5 h-3.5 text-slate-500 shrink-0" />
            <span className="text-slate-400">日期:</span>
            <span className="text-slate-200">{formatDate(selectedCommit.timestamp)}</span>
          </div>
        </div>

        {/* 父提交列表 */}
        {selectedCommit.parent_shas.length > 0 && (
          <div>
            <div className="text-slate-400 text-[11px] flex items-center gap-1.5 mb-1.5">
              <GitFork className="w-3.5 h-3.5 text-slate-500" />
              <span>父提交 ({selectedCommit.parent_shas.length}):</span>
            </div>
            <div className="space-y-1">
              {selectedCommit.parent_shas.map((parent) => (
                <div key={parent} className="px-2 py-1 bg-slate-950 rounded border border-slate-800/80 text-[11px] text-slate-400 truncate">
                  {parent}
                </div>
              ))}
            </div>
          </div>
        )}

        {/* 提交正文 */}
        <div>
          <div className="text-slate-400 text-[11px] font-semibold mb-1">提交说明</div>
          <div className="p-3 bg-slate-950 rounded border border-slate-800 text-slate-200 whitespace-pre-wrap leading-relaxed select-text font-mono text-[11px]">
            {selectedCommit.message || selectedCommit.summary}
          </div>
        </div>

        {/* 改动文件列表 */}
        <div>
          <div className="flex items-center justify-between text-slate-400 text-[11px] font-semibold mb-2">
            <span>变更文件列表</span>
            {commitDetail && (
              <div className="flex items-center gap-1 text-[10px]">
                <span className="text-emerald-400">+{commitDetail.total_additions}</span>
                <span className="text-slate-600">/</span>
                <span className="text-rose-400">-{commitDetail.total_deletions}</span>
              </div>
            )}
          </div>

          {detailLoading ? (
            <div className="text-center py-4 text-slate-500 text-xs">正在拉取文件变动...</div>
          ) : commitDetail && commitDetail.changed_files.length > 0 ? (
            <div className="space-y-1">
              {commitDetail.changed_files.map((file, idx) => (
                <div
                  key={idx}
                  className="flex items-center justify-between p-2 bg-slate-950/80 rounded border border-slate-800/60 hover:border-slate-700 transition-colors"
                >
                  <div className="flex items-center gap-2 truncate min-w-0 flex-1 mr-2">
                    {renderFileBadge(file.status)}
                    <FileCode2 className="w-3.5 h-3.5 text-slate-500 shrink-0" />
                    <span className="truncate text-[11px] text-slate-300" title={file.path}>
                      {file.path}
                    </span>
                  </div>
                  <div className="flex items-center gap-1 font-mono text-[10px] shrink-0">
                    <span className="text-emerald-400">+{file.additions}</span>
                    <span className="text-rose-400">-{file.deletions}</span>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div className="text-center py-4 text-slate-500 text-xs italic">无文件改动记录</div>
          )}
        </div>
      </div>
    </div>
  );
};
