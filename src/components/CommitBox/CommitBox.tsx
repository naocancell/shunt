/**
 * 提交编辑区组件 (CommitBox)
 * 多行提交说明输入、Ctrl+Enter 快捷键、字符统计、暂存区/说明空值防御及提交按钮
 */

import React, { useState, useRef } from 'react';
import { GitCommitHorizontal, Loader2, User, Rocket, X } from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const CommitBox: React.FC = () => {
  const {
    status,
    currentBranch,
    createCommit,
    quickCommitAndPush,
    loading,
    syncLoading,
    notice,
    clearNotice,
  } = useGitStore();

  const [message, setMessage] = useState('');
  const [authorName, setAuthorName] = useState('Rust Dev');
  const [authorEmail, setAuthorEmail] = useState('dev@mygit.com');
  const [showAuthorSettings, setShowAuthorSettings] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  const stagedCount = status.staged.length;
  const busy = loading || syncLoading;
  const isMessageEmpty = !message.trim();
  const isStagedEmpty = stagedCount === 0;
  const hasChanges =
    status.staged.length > 0 || status.unstaged.length > 0 || status.untracked.length > 0;
  const canCommit = !isMessageEmpty && !isStagedEmpty && !busy;
  // 一键流程自带全部暂存，因此只要求有变动 + 有提交说明
  const canQuick = !isMessageEmpty && hasChanges && !busy;

  // 首行摘要字符数
  const firstLine = message.split('\n')[0] || '';
  const summaryLength = firstLine.length;

  const handleCommit = async () => {
    if (!canCommit) return;
    await createCommit(message, authorName, authorEmail);
    setMessage('');
  };

  const handleQuick = async () => {
    if (!canQuick) return;
    const { committed } = await quickCommitAndPush(message, authorName, authorEmail);
    if (committed) setMessage('');
  };

  // Ctrl+Enter / Cmd+Enter 快捷提交
  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
      e.preventDefault();
      if (canCommit) {
        handleCommit();
      }
    }
  };

  return (
    <div className="bg-git-panel border-t border-git-border p-4 flex flex-col gap-2.5 shrink-0 select-none">
      {/* 头部：标题与身份切换 */}
      <div className="flex items-center justify-between text-[13px]">
        <span className="text-xs font-semibold uppercase tracking-wider text-git-muted">
          提交
        </span>
        <button
          onClick={() => setShowAuthorSettings(!showAuthorSettings)}
          className="flex items-center gap-1.5 text-xs text-git-muted hover:text-git-text transition-colors"
        >
          <User className="w-3 h-3" />
          <span>{authorName} &lt;{authorEmail}&gt;</span>
        </button>
      </div>

      {/* 提交者身份配置栏 */}
      {showAuthorSettings && (
        <div className="flex gap-2 p-2.5 bg-git-bg rounded-md border border-git-border text-[13px]">
          <div className="flex-1">
            <label className="text-xs text-git-faint block mb-1">作者姓名</label>
            <input
              type="text"
              value={authorName}
              onChange={(e) => setAuthorName(e.target.value)}
              className="w-full px-2.5 py-1.5 bg-git-panel border border-git-border rounded-md text-git-text focus:outline-none focus:border-git-accentEm font-mono text-[13px] transition-colors"
            />
          </div>
          <div className="flex-1">
            <label className="text-xs text-git-faint block mb-1">作者邮箱</label>
            <input
              type="email"
              value={authorEmail}
              onChange={(e) => setAuthorEmail(e.target.value)}
              className="w-full px-2.5 py-1.5 bg-git-panel border border-git-border rounded-md text-git-text focus:outline-none focus:border-git-accentEm font-mono text-[13px] transition-colors"
            />
          </div>
        </div>
      )}

      {/* 多行编辑器 */}
      <div className="relative">
        <textarea
          ref={textareaRef}
          value={message}
          onChange={(e) => setMessage(e.target.value)}
          onKeyDown={handleKeyDown}
          rows={4}
          placeholder="提交说明（首行为摘要）"
          className="w-full p-3 bg-git-bg border border-git-border rounded-md text-git-text placeholder-git-faint text-sm leading-relaxed focus:outline-none focus:border-git-accentEm resize-none transition-colors"
        />

        {/* 字符计数器 */}
        <div className="absolute right-2.5 bottom-2 text-xs font-mono text-git-faint pointer-events-none">
          <span className={summaryLength > 72 ? 'text-git-modified font-semibold' : ''}>
            {summaryLength}
          </span>
          /72
        </div>
      </div>

      {/* 一键操作结果提示 */}
      {notice && (
        <div
          className={`flex items-center justify-between gap-2 px-3 py-2 rounded-md border text-[13px] ${
            notice.kind === 'success'
              ? 'bg-git-addedBg text-git-added border-git-added/30'
              : 'bg-git-modifiedBg text-git-modified border-git-modified/30'
          }`}
        >
          <span className="truncate">{notice.message}</span>
          <button
            onClick={clearNotice}
            className="p-0.5 rounded hover:bg-git-hover transition-colors shrink-0"
            title="关闭提示"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}

      {/* 底部操作行 */}
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs text-git-faint shrink-0">Ctrl + Enter 提交</span>

        <div className="flex items-center gap-2">
        <button
          onClick={handleCommit}
          disabled={!canCommit}
          className={`px-4 py-2 rounded-md text-sm font-semibold flex items-center gap-1.5 transition-colors ${
            canCommit
              ? 'bg-git-primary hover:bg-git-primaryHover text-white'
              : 'bg-git-hover text-git-faint cursor-not-allowed border border-git-border'
          }`}
          title={
            isStagedEmpty
              ? '暂存区为空，请先暂存文件'
              : isMessageEmpty
              ? '请输入提交说明'
              : '创建提交'
          }
        >
          {loading ? (
            <>
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
              提交中…
            </>
          ) : (
            <>
              <GitCommitHorizontal className="w-3.5 h-3.5" />
              提交到 {currentBranch || 'HEAD'}
              {stagedCount > 0 ? `（${stagedCount}）` : ''}
            </>
          )}
        </button>

        <button
          onClick={handleQuick}
          disabled={!canQuick}
          className={`px-4 py-2 rounded-md text-sm font-semibold flex items-center gap-1.5 transition-colors ${
            canQuick
              ? 'bg-git-accentEm hover:bg-[#388bfd] text-white'
              : 'bg-git-hover text-git-faint cursor-not-allowed border border-git-border'
          }`}
          title={
            isMessageEmpty
              ? '请先输入提交说明'
              : !hasChanges
              ? '工作区没有可提交的变动'
              : '一键全部暂存 → 提交 → 推送（无关联远程时自动跳过推送）'
          }
        >
          {busy ? (
            <>
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
              执行中…
            </>
          ) : (
            <>
              <Rocket className="w-3.5 h-3.5" />
              一键提交推送
            </>
          )}
        </button>
        </div>
      </div>
    </div>
  );
};
