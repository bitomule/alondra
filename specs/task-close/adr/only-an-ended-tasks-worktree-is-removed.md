+++
title = "Only a worktree an ended task recorded is removed; one no task recorded is listed, never removed"
component = "task-close"
supersedes = "a-worktree-no-task-holds-is-removed"
+++

## Context

The sweep removed any clean, published, unlocked worktree under `.claude/worktrees/` or on the worktrees volume that no open task held. During the release of 0.3.102 on 2026-12-20, the release's own worktree qualified as soon as its branch was pushed, and the end of another task removed it while the release was still publishing.

## Decision

At each start of the daemon and when a task ends, Alondra removes only worktrees that a done or cancelled task recorded as its own, when they are unlocked, clean and every commit is in the default branch or on a remote; the branch stays. A worktree no task recorded is never removed: "alondra doctor" lists it. The release script locks its worktree while it runs. The user decided on 2026-12-21 that the sweep removes only worktrees of a task of Alondra.

## Consequences

Worktrees left by subagents or by hand stay until the user removes them; they show in "alondra doctor". A worktree in use outside Alondra is never deleted.

## Confirmation

`task-close.orphan-worktrees`.
