+++
title = "A task that waits with no agent keeps a worktree only for unpublished work"
component = "task-close"
supersedes = "an-idle-task-keeps-no-clean-worktree"
+++

## Context

The idle release ran only on a pause, a failed start and, for tasks that never started, the daemon's start. It also kept any worktree with commits over the default branch, pushed or not. On 2026-12-14 the internal disk fell to 3.6 GB while waiting tasks held about 1 GB of checkout each.

## Decision

Whenever an open task comes to wait with no agent process running, and at each start of the daemon, Alondra removes its worktree folder if it has no uncommitted or untracked file and every commit is in the default branch or on a remote. A detached HEAD, or a nested worktree holding work, keeps the folder. So does a lock another program put on it, by the same rule as for a task that ends: the folder and its record stay as they were, nobody is asked, and it is released the next time the task comes to wait or the daemon starts without the lock. A folder where specs the user approved are still to be written stays too, until they are written. So does one in use without an agent: while a command the node handed over runs there or the node was not told how it ended, and while Alondra brings the task's pull request up to date there. The branch stays. Before the task's agent starts again, before approved specs are written, or whenever its folder is missing, Alondra makes the folder again at the same path on the same branch.

## Consequences

A waiting task costs a checkout only while it holds work that exists nowhere else, another program has it locked, approved specs are about to be written in it, or a command or an update of its pull request is using it. The next start pays one checkout. Files git ignores in the worktree go with it.

## Confirmation

`task-close.idle-worktree-release`.
