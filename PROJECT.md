# Project: my-git Optimization & VS Code-Grade Upgrade

## Architecture
- Backend: Rust + Tauri 2.x, git2-rs + hardened Git CLI fallback under `src-tauri/src/git/` and `src-tauri/src/commands/`.
- Frontend: React 19 + TypeScript + Vite + Tailwind CSS under `src/`.
- Test Suites:
  - Unit & adversarial & feature integration tests in `src-tauri/tests/` (Cargo integration tests).
  - Workspace E2E & tier tests in `tests/` (integrated into root Cargo workspace).
  - Frontend unit tests in `src/tests/` (Vitest).
- CI: `.github/workflows/ci.yml` covering frontend typecheck/test/build and Rust workspace tests.

## Feature Inventory
| # | Feature | Description | Milestone | Status |
|---|---------|-------------|-----------|--------|
| 1 | P0-1 Path Traversal & `.git`/Symlink Hardening | Centralized `path_utils.rs` blocking traversal, absolute/UNC/drive/null, DOS names + trailing dots/spaces, `.git` metadata, and symlink escape; safe directory expansion in `staging_engine.rs` | M1 | DONE |
| 2 | P0-2 Safe Branch Deletion & CLI Guard | Two-stage `-d` -> `BranchNotMerged` (`UNMERGED_COUNT:N`) -> `-D`; `LC_ALL=C` + `--` option-injection protection | M2 | DONE |
| 3 | P0-4 Git CLI Timeout & Non-Interactive | 60s timeout + exponential backoff polling + `stdin(null)` + non-interactive env + preserve user `GIT_SSH_COMMAND` | M3 | DONE |
| 4 | P0-3 Workspace Integration & CI | Unified Cargo workspace (`src-tauri` + `tests`), removed redundant `tests/Cargo.lock`, added `.github/workflows/ci.yml` | M4 | DONE |
| 5 | Phase 2A Core Engine & Perf Upgrade | Annotated tag `peel_to_commit`, `refs/remotes/*` in graph, backend branch/search/file filters + checkpoint pagination cache, O(n) `diff.foreach` + `find_similar` + `parent_index`, `get_commit_file_diff`, untracked/special-path diff fix, 5000-line/1MB diff truncation | M5 | DONE |
| 6 | Phase 2A Advanced Git Workflows & Watcher | Hunk staging/unstaging/discarding, 4-way conflict reader/resolver & `abort_operation`, `checkout_commit`/`cherry_pick`/`revert`/`reset`/`merge_branch`/`rename_branch`/`amend`, Tag CRUD, structured Stash list/apply/drop/show_files, zero-dependency repo watcher (`git://repo-changed`) | M6 | DONE |

## Milestones
| # | Name | Scope | Dependencies | Status |
|---|------|-------|--------------|--------|
| M1 | P0-1 Path & Directory Safety | `path_utils.rs`, `staging_engine.rs`, `diff_generator.rs`, tests | none | DONE |
| M2 | P0-2 Safe Branch Deletion & CLI | `remote_and_branch.rs`, `cli_fallback.rs`, `Sidebar.tsx` | none | DONE |
| M3 | P0-4 CLI Timeout & Non-Interactive | `cli_fallback.rs`, tests | none | DONE |
| M4 | P0-3 Workspace & CI | Root `Cargo.toml`, `tests/`, `.github/workflows/ci.yml` | M1-M3 | DONE |
| M5 | Phase 2A Backend Engine & Perf | `graph_builder.rs`, `diff_generator.rs`, `status_tracker.rs`, `repo_manager.rs` | M1-M4 | DONE |
| M6 | Phase 2A Advanced Ops, Conflict & Watcher | `conflict.rs`, `operations.rs`, `watcher.rs`, `commands/*`, `lib.rs` | M5 | DONE |
