/**
 * 前端核心状态机与 Git API 单元与集成行为测试
 */

import { describe, it, expect, beforeEach, vi } from 'vitest';
import { useGitStore } from '../store/useGitStore';
import * as api from '../api/git';

describe('useGitStore 核心工作流与状态机测试', () => {
  beforeEach(() => {
    // 重置状态
    useGitStore.setState({
      repoPath: 'c:/CodeProject/RustProject/my-git',
      repoInfo: null,
      branches: null,
      currentBranch: null,
      status: {
        staged: [],
        unstaged: [],
        untracked: [],
        is_clean: true,
        has_conflicts: false,
      },
      selectedFile: null,
      fileDiff: null,
      commits: [],
      totalCommits: 0,
      selectedCommit: null,
      commitDetail: null,
      error: null,
    });
  });

  it('1. openRepo 应正确初始化仓库、分支、状态与提交图谱', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');

    const updated = useGitStore.getState();
    expect(updated.repoInfo).not.toBeNull();
    expect(updated.repoInfo?.name).toBe('my-git');
    expect(updated.branches?.local_branches).toContain('main');
    expect(updated.currentBranch).toBe('main');
    expect(updated.commits.length).toBeGreaterThan(0);
  });

  it('2. 暂存单文件与撤销暂存操作状态转移', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');

    const fileToStage = 'src/store/useGitStore.ts';
    await store.stageFiles([fileToStage]);

    let state = useGitStore.getState();
    expect(state.status.staged.some((f) => f.path === fileToStage)).toBe(true);
    expect(state.status.unstaged.some((f) => f.path === fileToStage)).toBe(false);

    // 取消暂存
    await store.unstageFiles([fileToStage]);
    state = useGitStore.getState();
    expect(state.status.staged.some((f) => f.path === fileToStage)).toBe(false);
    expect(state.status.unstaged.some((f) => f.path === fileToStage)).toBe(true);
  });

  it('3. 全部暂存与全部取消暂存', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');

    await store.stageAll();
    let state = useGitStore.getState();
    expect(state.status.unstaged.length).toBe(0);
    expect(state.status.untracked.length).toBe(0);
    expect(state.status.staged.length).toBeGreaterThan(0);

    await store.unstageAll();
    state = useGitStore.getState();
    expect(state.status.staged.length).toBe(0);
    expect(state.status.unstaged.length).toBeGreaterThan(0);
  });

  it('4. 提交校验：空暂存区或空说明时必须正确拦截', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');
    await store.unstageAll();

    // 暂存区为空时尝试提交
    await store.createCommit('feat: 测试空提交');
    let state = useGitStore.getState();
    expect(state.error?.code).toBe('EMPTY_INDEX');

    // 暂存部分文件后尝试提交空信息
    store.clearError();
    await store.stageAll();
    await store.createCommit('   ');
    state = useGitStore.getState();
    expect(state.error?.code).toBe('EMPTY_COMMIT_MESSAGE');
  });

  it('5. 成功提交后应推进提交树并重置暂存区', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');
    await store.stageAll();

    const previousCount = useGitStore.getState().commits.length;
    await store.createCommit('feat: 单元测试自动提交');

    const state = useGitStore.getState();
    expect(state.error).toBeNull();
    expect(state.status.staged.length).toBe(0);
    expect(state.commits.length).toBe(previousCount + 1);
    expect(state.commits[0].summary).toBe('feat: 单元测试自动提交');
    expect(state.commits[0].refs.some((r) => r.name === 'main' && r.is_head)).toBe(true);
  });

  it('6. 选择提交节点并拉取详情抽屉数据', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');

    const currentCommits = useGitStore.getState().commits;
    expect(currentCommits.length).toBeGreaterThan(0);
    const firstCommit = currentCommits[0];
    await store.selectCommit(firstCommit);

    const state = useGitStore.getState();
    expect(state.selectedCommit?.sha).toBe(firstCommit.sha);
    expect(state.commitDetail).not.toBeNull();
    expect(state.commitDetail?.changed_files.length).toBeGreaterThan(0);
  });

  it('7. Unified Diff 数据契约与 Hunk 结构验证', async () => {
    const diff = await api.getFileDiff('c:/CodeProject/RustProject/my-git', 'src/App.tsx', false);
    expect(diff.file_path).toBe('src/App.tsx');
    expect(diff.is_binary).toBe(false);
    expect(diff.hunks.length).toBeGreaterThan(0);
    expect(diff.hunks[0].lines.some((l) => l.line_type === 'ADDITION')).toBe(true);
  });
});

describe('quickCommitAndPush 一键提交推送', () => {
  it('8. 无关联远程时提交成功并跳过推送（notice 提示）', async () => {
    // 用全新模块状态验证完整编排链：stageAll → commit → 跳过 push
    vi.resetModules();
    const { useGitStore: freshStore } = await import('../store/useGitStore');
    await freshStore.getState().openRepo('c:/CodeProject/RustProject/my-git');

    const res = await freshStore.getState().quickCommitAndPush('feat: 一键测试提交');
    const state = freshStore.getState();
    expect(res.committed).toBe(true);
    expect(res.pushed).toBe(false);
    expect(state.error).toBeNull();
    expect(state.notice?.message).toContain('跳过推送');
    expect(state.status.staged.length).toBe(0);
  });

  it('9. 空提交说明必须拦截且不产生提交', async () => {
    const store = useGitStore.getState();
    await store.openRepo('c:/CodeProject/RustProject/my-git');
    const before = useGitStore.getState().commits.length;

    const res = await store.quickCommitAndPush('   ');
    const state = useGitStore.getState();
    expect(res.committed).toBe(false);
    expect(res.pushed).toBe(false);
    expect(state.error?.code).toBe('EMPTY_COMMIT_MESSAGE');
    expect(state.commits.length).toBe(before);
  });
});
