/**
 * 60fps 提交历史与分支拓扑图谱组件 (CommitGraph)
 * 采用 HTML5 Canvas 绘制三次贝塞尔拓扑车道 + @tanstack/react-virtual 虚拟化滚动双层混合架构
 */

import React, { useRef, useEffect, useMemo, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  GitCommit,
  GitBranch,
  Tag,
  Copy,
  Check,
  Search,
  Layers,
} from 'lucide-react';
import { useGitStore } from '../../store/useGitStore';
import { CommitDetailDrawer } from './CommitDetailDrawer';
import type { CommitNode } from '../../types/git';

// 渲染几何常量
const GRAPH_CONFIG = {
  ROW_HEIGHT: 36,
  LANE_WIDTH: 18,
  LANE_OFFSET: 18,
  NODE_RADIUS: 4.5,
  LINE_WIDTH: 2,
  COLORS: [
    '#38bdf8', // 天蓝色 (主干)
    '#34d399', // 翡翠绿
    '#fbbf24', // 琥珀黄
    '#f472b6', // 粉桃色
    '#a78bfa', // 罗兰紫
    '#fb923c', // 珊瑚橙
    '#4ade80', // 鲜草绿
    '#22d3ee', // 青蓝色
  ],
};

function getLaneColor(lane: number): string {
  return GRAPH_CONFIG.COLORS[lane % GRAPH_CONFIG.COLORS.length];
}

export const CommitGraph: React.FC = () => {
  const { commits, selectedCommit, selectCommit } = useGitStore();
  const [filterKeyword, setFilterKeyword] = useState('');
  const [copiedSha, setCopiedSha] = useState<string | null>(null);

  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  // 过滤后的提交列表
  const filteredCommits = useMemo(() => {
    if (!filterKeyword.trim()) return commits;
    const kw = filterKeyword.toLowerCase();
    return commits.filter(
      (c) =>
        c.summary.toLowerCase().includes(kw) ||
        c.author_name.toLowerCase().includes(kw) ||
        c.short_sha.toLowerCase().includes(kw)
    );
  }, [commits, filterKeyword]);

  // 提交 SHA 到索引的映射表，避免每帧 O(N) 线性查找
  const shaToIndex = useMemo(
    () => new Map(filteredCommits.map((c, i) => [c.sha, i])),
    [filteredCommits]
  );

  // 计算最大车道数以动态分配 Canvas 宽度
  const maxLane = useMemo(() => {
    if (filteredCommits.length === 0) return 0;
    return Math.max(...filteredCommits.map((c) => c.lane), 0);
  }, [filteredCommits]);

  const graphWidth = Math.max(3, maxLane + 1) * GRAPH_CONFIG.LANE_WIDTH + 24;

  // 监听容器尺寸变化以响应式触发 Canvas 重绘
  const [containerHeight, setContainerHeight] = useState(0);
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        setContainerHeight(entry.contentRect.height);
      }
    });

    observer.observe(container);
    return () => observer.disconnect();
  }, []);

  // 接入 Headless 虚拟化滚动引擎
  const rowVirtualizer = useVirtualizer({
    count: filteredCommits.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => GRAPH_CONFIG.ROW_HEIGHT,
    overscan: 10,
  });

  const virtualItems = rowVirtualizer.getVirtualItems();

  // Canvas 视口贝塞尔拓扑与跨视口连线绘制
  useEffect(() => {
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container) return;

    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const width = graphWidth;
    const height = container.clientHeight;

    // 高分屏 DPR 缩放防模糊
    canvas.width = width * dpr;
    canvas.height = height * dpr;
    canvas.style.width = `${width}px`;
    canvas.style.height = `${height}px`;

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, width, height);

    if (virtualItems.length === 0) {
      ctx.restore();
      return;
    }

    const scrollTop = container.scrollTop;
    const startIndex = Math.max(0, virtualItems[0].index - 3);
    const endIndex = Math.min(filteredCommits.length - 1, virtualItems[virtualItems.length - 1].index + 3);

    const { ROW_HEIGHT, LANE_WIDTH, LANE_OFFSET, NODE_RADIUS, LINE_WIDTH } = GRAPH_CONFIG;

    ctx.lineWidth = LINE_WIDTH;
    ctx.lineCap = 'round';

    // 1. 绘制跨视口贝塞尔拓扑连线 (垂直跨度与当前视口 [0, height] 相交的所有连线)
    for (let i = 0; i < filteredCommits.length; i++) {
      const commit = filteredCommits[i];
      if (!commit.connections || commit.connections.length === 0) continue;

      const fromX = commit.lane * LANE_WIDTH + LANE_OFFSET;
      const fromY = i * ROW_HEIGHT + ROW_HEIGHT / 2 - scrollTop;

      for (const conn of commit.connections) {
        const parentIdx = shaToIndex.get(conn.parent_sha);
        if (parentIdx === undefined) continue;

        const toX = conn.to_lane * LANE_WIDTH + LANE_OFFSET;
        const toY = parentIdx * ROW_HEIGHT + ROW_HEIGHT / 2 - scrollTop;

        // 连线垂直跨度与当前可视视口 [0, height] 相交判定
        if (Math.min(fromY, toY) > height || Math.max(fromY, toY) < 0) {
          continue;
        }

        ctx.beginPath();
        ctx.strokeStyle = getLaneColor(commit.lane);

        if (fromX === toX) {
          // 同车道直行垂直连线
          ctx.moveTo(fromX, fromY);
          ctx.lineTo(toX, toY);
        } else {
          // 跨车道平滑三次贝塞尔汇聚曲线 (S-curve)
          const controlY1 = fromY + (toY - fromY) * 0.45;
          const controlY2 = fromY + (toY - fromY) * 0.55;
          ctx.moveTo(fromX, fromY);
          ctx.bezierCurveTo(fromX, controlY1, toX, controlY2, toX, toY);
        }
        ctx.stroke();
      }
    }

    // 2. 绘制可见区域内的节点圆点
    for (let i = startIndex; i <= endIndex; i++) {
      const commit = filteredCommits[i];
      const x = commit.lane * LANE_WIDTH + LANE_OFFSET;
      const y = i * ROW_HEIGHT + ROW_HEIGHT / 2 - scrollTop;

      if (y < -ROW_HEIGHT || y > height + ROW_HEIGHT) continue;

      // 外圆彩色车道节点
      ctx.beginPath();
      ctx.arc(x, y, NODE_RADIUS, 0, Math.PI * 2);
      ctx.fillStyle = getLaneColor(commit.lane);
      ctx.fill();

      // 内圆深色中心核
      ctx.beginPath();
      ctx.arc(x, y, NODE_RADIUS - 2, 0, Math.PI * 2);
      ctx.fillStyle = '#020617';
      ctx.fill();
    }

    ctx.restore();
  }, [virtualItems, filteredCommits, graphWidth, shaToIndex, containerHeight]);

  const handleCopySha = (sha: string, e: React.MouseEvent) => {
    e.stopPropagation();
    navigator.clipboard.writeText(sha);
    setCopiedSha(sha);
    setTimeout(() => setCopiedSha(null), 1500);
  };

  const formatRelativeTime = (timestamp: number) => {
    const diff = Math.floor(Date.now() / 1000) - timestamp;
    if (diff < 60) return '刚刚';
    if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
    if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
    if (diff < 2592000) return `${Math.floor(diff / 86400)} 天前`;
    return new Date(timestamp * 1000).toLocaleDateString('zh-CN');
  };

  return (
    <div className="flex-1 flex flex-col h-full bg-slate-950 overflow-hidden select-none">
      {/* 顶部搜索过滤工具栏 */}
      <div className="px-4 py-2.5 bg-slate-900/80 border-b border-slate-800 flex items-center justify-between shrink-0">
        <div className="flex items-center gap-2">
          <Layers className="w-4 h-4 text-sky-400" />
          <span className="text-xs font-semibold text-slate-200">提交拓扑历史</span>
          <span className="text-[10px] font-mono px-1.5 py-0.2 rounded bg-slate-800 text-slate-400 border border-slate-700">
            共 {filteredCommits.length} 个提交
          </span>
        </div>

        <div className="relative w-64">
          <Search className="w-3.5 h-3.5 absolute left-2.5 top-2 text-slate-500" />
          <input
            type="text"
            value={filterKeyword}
            onChange={(e) => setFilterKeyword(e.target.value)}
            placeholder="搜索提交、作者或 SHA..."
            className="w-full pl-8 pr-2.5 py-1 text-xs bg-slate-950 border border-slate-700 rounded text-slate-200 placeholder-slate-500 focus:outline-none focus:border-sky-500 font-mono"
          />
        </div>
      </div>

      {/* 主视图区：包含虚拟列表与侧滑详情抽屉 */}
      <div className="flex-1 flex overflow-hidden relative">
        {/* 虚拟滚动容器 */}
        <div
          ref={containerRef}
          className="flex-1 overflow-y-auto overflow-x-hidden relative h-full"
        >
          {/* 固定背景 Canvas (不阻断 DOM 鼠标点击) */}
          <canvas
            ref={canvasRef}
            className="sticky top-0 left-0 pointer-events-none z-10"
            style={{ width: `${graphWidth}px` }}
          />

          {/* 虚拟 DOM 列表承载层 */}
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'absolute',
              top: 0,
              left: 0,
            }}
          >
            {virtualItems.map((virtualItem) => {
              const commit = filteredCommits[virtualItem.index];
              const isSelected = selectedCommit?.sha === commit.sha;

              return (
                <div
                  key={commit.sha}
                  onClick={() => selectCommit(commit)}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    height: `${virtualItem.size}px`,
                    transform: `translateY(${virtualItem.start}px)`,
                  }}
                  className={`flex items-center px-2 cursor-pointer transition-colors border-b border-slate-900/60 group text-xs ${
                    isSelected
                      ? 'bg-sky-950/70 text-white font-medium border-l-2 border-sky-400'
                      : 'hover:bg-slate-900/50 text-slate-300'
                  }`}
                >
                  {/* 给底层 Canvas 拓扑线条留出的透明占位区 */}
                  <div
                    style={{ width: `${graphWidth}px` }}
                    className="shrink-0 pointer-events-none"
                  />

                  {/* 提交摘要与 Refs 胶囊徽章 */}
                  <div className="flex items-center gap-2 flex-1 min-w-0 mr-4">
                    {/* 分支与标签徽章 (Badges) */}
                    {commit.refs.map((ref) => (
                      <span
                        key={ref.name}
                        className={`text-[10px] font-mono px-1.5 py-0.2 rounded font-semibold inline-flex items-center gap-1 shrink-0 ${
                          ref.is_head
                            ? 'bg-sky-500/20 text-sky-300 border border-sky-500/50'
                            : ref.is_remote
                            ? 'bg-purple-500/20 text-purple-300 border border-purple-500/50'
                            : ref.is_tag
                            ? 'bg-amber-500/20 text-amber-300 border border-amber-500/50'
                            : 'bg-slate-800 text-slate-400 border border-slate-700'
                        }`}
                      >
                        {ref.is_tag ? (
                          <Tag className="w-2.5 h-2.5" />
                        ) : (
                          <GitBranch className="w-2.5 h-2.5" />
                        )}
                        <span>{ref.name}</span>
                      </span>
                    ))}

                    {/* 提交首行摘要 */}
                    <span className="truncate font-sans font-medium text-slate-200" title={commit.summary}>
                      {commit.summary}
                    </span>
                  </div>

                  {/* 作者姓名 */}
                  <div className="w-28 text-slate-400 truncate text-[11px] shrink-0 font-mono">
                    {commit.author_name}
                  </div>

                  {/* 提交日期 */}
                  <div className="w-24 text-slate-500 text-[11px] shrink-0 text-right font-mono">
                    {formatRelativeTime(commit.timestamp)}
                  </div>

                  {/* Short SHA 与复制按钮 */}
                  <div className="w-24 pl-3 flex items-center justify-end shrink-0">
                    <button
                      onClick={(e) => handleCopySha(commit.sha, e)}
                      title="复制完整 SHA"
                      className="px-1.5 py-0.5 rounded bg-slate-900 border border-slate-800 hover:border-slate-600 font-mono text-[10px] text-slate-400 hover:text-slate-200 flex items-center gap-1 transition-colors"
                    >
                      {copiedSha === commit.sha ? (
                        <Check className="w-2.5 h-2.5 text-emerald-400" />
                      ) : (
                        <Copy className="w-2.5 h-2.5 text-slate-500" />
                      )}
                      <span>{commit.short_sha}</span>
                    </button>
                  </div>
                </div>
              );
            })}

            {filteredCommits.length === 0 && (
              <div className="p-12 text-center text-slate-500 flex flex-col items-center gap-2">
                <GitCommit className="w-10 h-10 text-slate-700" />
                <span className="text-sm font-medium">暂无匹配的提交历史</span>
              </div>
            )}
          </div>
        </div>

        {/* 侧滑抽屉：选中的提交详情 */}
        {selectedCommit && (
          <CommitDetailDrawer onClose={() => selectCommit(null)} />
        )}
      </div>
    </div>
  );
};
