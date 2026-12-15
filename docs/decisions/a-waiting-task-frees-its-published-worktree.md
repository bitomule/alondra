+++
id = "a-waiting-task-frees-its-published-worktree"
title = "A task that waits with no agent keeps a worktree only for unpublished work"
status = "accepted"
date = "2026-12-14"
supersedes = ["an-idle-task-keeps-no-clean-worktree"]
superseded_by = ""
+++

## Context

The idle release ran only on a pause, a failed start and, for tasks that never started, the daemon's start. It also kept any worktree with commits over the default branch, pushed or not. On 2026-12-14 the internal disk fell to 3.6 GB while waiting tasks held about 1 GB of checkout each.

## Decision

Whenever an open task comes to wait with no agent process running, and at each start of the daemon, Alondra removes its worktree folder if it has no uncommitted or untracked file and every commit is in the default branch or on a remote. A detached HEAD, or a nested worktree holding work, keeps the folder. The branch stays. Before the task's agent starts again, or whenever its folder is missing, Alondra makes the folder again at the same path on the same branch.

## Consequences

A waiting task costs a checkout only while it holds work that exists nowhere else. The next start pays one checkout. Files git ignores in the worktree go with it.

## Confirmation

`task-close.idle-worktree-release`.
