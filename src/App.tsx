/**
 * 根应用组件 (App)
 * 编排 Sidebar、StatusPanel、DiffViewer、CommitBox 及 CommitGraph 等模块
 */

import React, { useEffect } from 'react';
import { Header } from './components/Header/Header';
import { Sidebar } from './components/Sidebar/Sidebar';
import { StatusPanel } from './components/StatusPanel/StatusPanel';
import { DiffViewer } from './components/DiffViewer/DiffViewer';
import { CommitBox } from './components/CommitBox/CommitBox';
import { CommitGraph } from './components/CommitGraph/CommitGraph';
import { ErrorAlert } from './components/Common/ErrorAlert';
import { useGitStore } from './store/useGitStore';
import { isTauriEnvironment } from './api/git';

export const App: React.FC = () => {
  const { repoPath, openRepo, repoInfo, activeView, repositories } = useGitStore();

  // 组件挂载时恢复上次仓库（多仓库列表首个优先），无历史则用默认路径
  useEffect(() => {
    const initial = repositories?.[0]?.path || repoPath;
    openRepo(initial);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const inTauri = isTauriEnvironment();

  return (
    <div className="flex flex-col h-screen w-screen bg-git-bg text-git-text overflow-hidden select-none font-sans">
      {/* 顶部 Header */}
      <Header />

      {/* 统一异常通知条 */}
      <ErrorAlert />

      {/* 主工作区分割布局 */}
      <div className="flex-1 flex overflow-hidden">
        {/* 左侧边栏：仓库与分支管理 */}
        <Sidebar />

        {/* 主内容区域 */}
        {activeView === 'changes' ? (
          <main className="flex-1 flex overflow-hidden">
            {/* 工作区变动面板 (3 折叠三态文件列表) */}
            <StatusPanel />

            {/* 右侧差异对比区与提交编辑区 */}
            <section className="flex-1 flex flex-col h-full overflow-hidden bg-git-bg">
              {/* Unified Diff 代码差异视图 */}
              <DiffViewer />

              {/* 提交编辑区 */}
              <CommitBox />
            </section>
          </main>
        ) : (
          /* 提交图谱视图 (60fps Canvas + 虚拟滚动) */
          <main className="flex-1 flex overflow-hidden">
            <CommitGraph />
          </main>
        )}
      </div>

      {/* 底部状态栏 */}
      <footer className="h-6 bg-git-panel border-t border-git-border px-3 flex items-center justify-between text-[11px] text-git-muted shrink-0">
        <div className="flex items-center gap-3">
          <span className="flex items-center gap-1.5">
            <span className={`w-1.5 h-1.5 rounded-full ${inTauri ? 'bg-git-added' : 'bg-git-accent'}`} />
            <span>{inTauri ? 'Tauri' : '浏览器预览'}</span>
          </span>
          {repoInfo?.head_commit_sha && (
            <span className="font-mono">HEAD {repoInfo.head_commit_sha.substring(0, 7)}</span>
          )}
        </div>

        <div className="flex items-center gap-3">
          <span>UTF-8</span>
          <span className="text-git-faint">my-git</span>
        </div>
      </footer>
    </div>
  );
};

export default App;
