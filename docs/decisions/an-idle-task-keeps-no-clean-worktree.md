+++
id = "an-idle-task-keeps-no-clean-worktree"
title = "A task with no node to work keeps no worktree without work of its own"
status = "superseded"
date = "2026-12-10"
supersedes = []
superseded_by = "a-waiting-task-frees-its-published-worktree"
+++

## Context

A task's worktree was made at its first launch, before Alondra checked for a free slot, and kept
until the task ended. Tasks queued for a slot, waiting for a dependency or paused held about 1 GB
of checkout each on the internal disk: on 2026-12-10, 46 worktrees took 35 GB, 22 of them of tasks
that had never started, and the disk gate held new starts back.

## Decision

A task's worktree is made when the task is admitted to a node, never before. When a task stops to
wait with its agent process stopped (a pause by the user or by Alondra), or its start fails after
the worktree was made, Alondra removes the worktree folder if it holds no work of its own: no
commit over the default branch of its remote, no uncommitted or untracked file. The branch stays.
Before the agent of the task starts again, Alondra makes the folder again at the same path from
that branch, so the session resumes in the folder it was written from. A worktree with work of its
own stays untouched, pushed or not; Alondra never commits or pushes on the task's behalf. Each start
of the daemon removes, by the same rule, the worktrees of open tasks that never started, and logs
how many and how much space was freed.

## Consequences

A queued or paused task without work of its own costs no checkout space. The next start pays one
checkout. Bazel's output base of that path is kept, so the first build after it stays incremental.
A task that waits while its agent process still runs (a resting node waiting for the user or for
another task) keeps its worktree, since its agent may read it at any moment. Files git ignores in
the worktree go with it.

## Confirmation

`task-close.idle-worktree-release`.
