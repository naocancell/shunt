/**
 * 提交详情检视抽屉 (CommitDetailDrawer)
 * 呈现选中 Commit 的完整 SHA、作者/提交者信息、父节点列表、提交正文及改动文件列表
 */

import React from 'react';
import {
  X,
  GitCommitHorizontal,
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

// 状态码 → 配色映射
const STATUS_STYLES: Record<string, { label: string; className: string }> = {
  ADDED: { label: 'A', className: 'text-git-added' },
  DELETED: { label: 'D', className: 'text-git-deleted' },
  MODIFIED: { label: 'M', className: 'text-git-modified' },
};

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
    const style = STATUS_STYLES[status] ?? STATUS_STYLES.MODIFIED;
    return (
      <span className={`w-3.5 text-right text-[11px] font-semibold font-mono shrink-0 ${style.className}`}>
        {style.label}
      </span>
    );
  };

  const sectionLabel = 'text-[11px] font-semibold uppercase tracking-wider text-git-muted mb-1.5';

  return (
    <div className="w-96 min-w-[320px] max-w-[420px] bg-git-panel border-l border-git-border flex flex-col h-full z-20 shadow-2xl drawer-enter">
      {/* 头部条 */}
      <div className="px-4 py-2.5 border-b border-git-border flex items-center justify-between">
        <div className="flex items-center gap-2">
          <GitCommitHorizontal className="w-4 h-4 text-git-faint" />
          <span className="text-sm font-semibold text-git-text">提交详情</span>
        </div>
        <button
          onClick={onClose}
          className="p-1 rounded text-git-muted hover:text-git-text hover:bg-git-hover transition-colors"
          title="关闭"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* 详细内容区 */}
      <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs">
        {/* SHA */}
        <div className="bg-git-bg p-2.5 rounded-md border border-git-border space-y-1.5">
          <div className="flex items-center justify-between text-git-muted text-[11px]">
            <span>SHA</span>
            <button
              onClick={handleCopySha}
              className="flex items-center gap-1 text-git-accent hover:text-git-text transition-colors"
            >
              {copiedSha ? <Check className="w-3 h-3 text-git-added" /> : <Copy className="w-3 h-3" />}
              <span>{copiedSha ? '已复制' : '复制'}</span>
            </button>
          </div>
          <div className="text-git-text break-all text-[11px] select-text font-mono">
            {selectedCommit.sha}
          </div>
        </div>

        {/* 作者与时间 */}
        <div className="space-y-1.5 text-git-muted">
          <div className="flex items-center gap-2">
            <User className="w-3.5 h-3.5 text-git-faint shrink-0" />
            <span className="text-git-text">{selectedCommit.author_name}</span>
            <span className="text-git-faint text-[11px] font-mono">&lt;{selectedCommit.author_email}&gt;</span>
          </div>
          <div className="flex items-center gap-2">
            <Calendar className="w-3.5 h-3.5 text-git-faint shrink-0" />
            <span>{formatDate(selectedCommit.timestamp)}</span>
          </div>
        </div>

        {/* 父提交列表 */}
        {selectedCommit.parent_shas.length > 0 && (
          <div>
            <div className={`${sectionLabel} flex items-center gap-1.5`}>
              <GitFork className="w-3.5 h-3.5 text-git-faint" />
              <span>父提交（{selectedCommit.parent_shas.length}）</span>
            </div>
            <div className="space-y-1">
              {selectedCommit.parent_shas.map((parent) => (
                <div key={parent} className="px-2 py-1 bg-git-bg rounded-md border border-git-border text-[11px] text-git-muted truncate font-mono">
                  {parent}
                </div>
              ))}
            </div>
          </div>
        )}

        {/* 提交正文 */}
        <div>
          <div className={sectionLabel}>提交说明</div>
          <div className="p-3 bg-git-bg rounded-md border border-git-border text-git-text whitespace-pre-wrap leading-relaxed select-text font-mono text-[11px]">
            {selectedCommit.message || selectedCommit.summary}
          </div>
        </div>

        {/* 改动文件列表 */}
        <div>
          <div className="flex items-center justify-between mb-1.5">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-git-muted">
              变更文件
            </span>
            {commitDetail && (
              <div className="flex items-center gap-1 text-[11px] font-mono">
                <span className="text-git-added">+{commitDetail.total_additions}</span>
                <span className="text-git-faint">/</span>
                <span className="text-git-deleted">-{commitDetail.total_deletions}</span>
              </div>
            )}
          </div>

          {detailLoading ? (
            <div className="text-center py-4 text-git-faint text-xs">正在拉取文件变动…</div>
          ) : commitDetail && commitDetail.changed_files.length > 0 ? (
            <div className="space-y-px">
              {commitDetail.changed_files.map((file, idx) => (
                <div
                  key={idx}
                  className="flex items-center justify-between px-2 py-1.5 rounded-md hover:bg-git-hover transition-colors"
                >
                  <div className="flex items-center gap-1.5 truncate min-w-0 flex-1 mr-2">
                    <FileCode2 className="w-3.5 h-3.5 text-git-faint shrink-0" />
                    <span className="truncate text-[11px] text-git-text font-mono" title={file.path}>
                      {file.path}
                    </span>
                    {renderFileBadge(file.status)}
                  </div>
                  <div className="flex items-center gap-1 font-mono text-[10px] shrink-0">
                    <span className="text-git-added">+{file.additions}</span>
                    <span className="text-git-deleted">-{file.deletions}</span>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div className="text-center py-4 text-git-faint text-xs">无文件改动记录</div>
          )}
        </div>
      </div>
    </div>
  );
};
