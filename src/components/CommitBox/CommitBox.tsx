/**
 * 提交编辑区组件 (CommitBox)
 * 多行提交说明输入、Ctrl+Enter 快捷键、字符统计、暂存区/说明空值防御及原子提交按钮
 */

import React, { useState, useEffect, useRef } from 'react';
import { GitCommit, Loader2, User, CornerDownLeft } from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';

export const CommitBox: React.FC = () => {
  const {
    status,
    currentBranch,
    createCommit,
    loading,
  } = useGitStore();

  const [message, setMessage] = useState('');
  const [authorName, setAuthorName] = useState('Rust Dev');
  const [authorEmail, setAuthorEmail] = useState('dev@mygit.com');
  const [showAuthorSettings, setShowAuthorSettings] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  const stagedCount = status.staged.length;
  const isMessageEmpty = !message.trim();
  const isStagedEmpty = stagedCount === 0;
  const canCommit = !isMessageEmpty && !isStagedEmpty && !loading;

  // 首行摘要字符数
  const firstLine = message.split('\n')[0] || '';
  const summaryLength = firstLine.length;

  const handleCommit = async () => {
    if (!canCommit) return;
    await createCommit(message, authorName, authorEmail);
    setMessage('');
  };

  // 全局/局部监听快捷键 Ctrl+Enter 或 Cmd+Enter
  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
      e.preventDefault();
      if (canCommit) {
        handleCommit();
      }
    }
  };

  return (
    <div className="bg-slate-900/90 border-t border-slate-800 p-3 flex flex-col gap-2 shrink-0 select-none">
      {/* 头部：标题与身份展开切换 */}
      <div className="flex items-center justify-between text-xs text-slate-400">
        <div className="flex items-center gap-1.5 font-semibold text-slate-300">
          <GitCommit className="w-4 h-4 text-sky-400" />
          <span>编写提交说明</span>
        </div>
        <button
          onClick={() => setShowAuthorSettings(!showAuthorSettings)}
          className="flex items-center gap-1 text-[11px] text-slate-400 hover:text-slate-200 transition-colors"
        >
          <User className="w-3 h-3" />
          <span>{authorName} &lt;{authorEmail}&gt;</span>
        </button>
      </div>

      {/* 提交者身份轻量配置栏 */}
      {showAuthorSettings && (
        <div className="flex gap-2 p-2 bg-slate-950 rounded border border-slate-800 text-xs">
          <div className="flex-1">
            <label className="text-[10px] text-slate-500 block mb-0.5">作者姓名</label>
            <input
              type="text"
              value={authorName}
              onChange={(e) => setAuthorName(e.target.value)}
              className="w-full px-2 py-1 bg-slate-900 border border-slate-700 rounded text-slate-200 focus:outline-none focus:border-sky-500 font-mono text-xs"
            />
          </div>
          <div className="flex-1">
            <label className="text-[10px] text-slate-500 block mb-0.5">作者邮箱</label>
            <input
              type="email"
              value={authorEmail}
              onChange={(e) => setAuthorEmail(e.target.value)}
              className="w-full px-2 py-1 bg-slate-900 border border-slate-700 rounded text-slate-200 focus:outline-none focus:border-sky-500 font-mono text-xs"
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
          rows={3}
          placeholder="提交摘要 (首行概括变更，按 Ctrl+Enter 提交)..."
          className="w-full p-2.5 bg-slate-950 border border-slate-700 rounded-md text-slate-200 placeholder-slate-500 text-xs font-mono focus:outline-none focus:border-sky-500 focus:ring-1 focus:ring-sky-500 resize-none"
        />

        {/* 字符计数器 */}
        <div className="absolute right-2.5 bottom-2 text-[10px] font-mono text-slate-500 pointer-events-none">
          <span className={summaryLength > 72 ? 'text-amber-400 font-bold' : ''}>
            {summaryLength}
          </span>
          <span className="text-slate-600">/72</span>
        </div>
      </div>

      {/* 底部操作行 */}
      <div className="flex items-center justify-between">
        <div className="text-[11px] text-slate-500 flex items-center gap-1">
          <CornerDownLeft className="w-3 h-3 text-slate-600" />
          <span>按 <kbd className="px-1 py-0.5 bg-slate-800 border border-slate-700 rounded text-[10px] text-slate-300">Ctrl</kbd> + <kbd className="px-1 py-0.5 bg-slate-800 border border-slate-700 rounded text-[10px] text-slate-300">Enter</kbd> 快捷提交</span>
        </div>

        <button
          onClick={handleCommit}
          disabled={!canCommit}
          className={`px-3.5 py-1.5 rounded-md text-xs font-semibold flex items-center gap-1.5 transition-all shadow-sm ${
            canCommit
              ? 'bg-sky-600 hover:bg-sky-500 text-white cursor-pointer shadow-sky-900/30'
              : 'bg-slate-800 text-slate-500 cursor-not-allowed'
          }`}
          title={
            isStagedEmpty
              ? '暂存区暂无变动，请先暂存文件'
              : isMessageEmpty
              ? '请输入提交说明'
              : '执行原子提交'
          }
        >
          {loading ? (
            <>
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
              <span>提交中...</span>
            </>
          ) : (
            <>
              <GitCommit className="w-3.5 h-3.5" />
              <span>
                提交到 '{currentBranch || 'HEAD'}'
                {stagedCount > 0 ? ` (${stagedCount} 个文件)` : ''}
              </span>
            </>
          )}
        </button>
      </div>
    </div>
  );
};
