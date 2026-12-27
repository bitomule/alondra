+++
title = "Only a worktree an ended task recorded is removed; one no task recorded is listed, never removed"
component = "task-close"
supersedes = "a-worktree-no-task-holds-is-removed"
+++

## Context

The sweep removed any clean, published, unlocked worktree under `.claude/worktrees/` or on the worktrees volume that no open task held. During the release of 0.3.102 on 2026-12-20, the release's own worktree qualified as soon as its branch was pushed, and the end of another task removed it while the release was still publishing.

Leaving a locked worktree on disk opened a second gap: when the ending task had recorded it, its record never ended, so the task could not end either, and taking the lock off did not help.

## Decision

At each start of the daemon and when a task ends, Alondra removes only worktrees that a done or cancelled task recorded as its own, when they are unlocked, clean and every commit is in the default branch or on a remote; the branch stays. A worktree no task recorded is never removed: "alondra doctor" lists it. The release script locks its worktree while it runs. The user decided on 2026-12-21 that the sweep removes only worktrees of a task of Alondra.

The one exception is a subagent folder ("agent-" and an identifier under `.claude/worktrees`) that no task holds, which `an-ownerless-subagent-worktree-is-alondras-to-clean` covers.

A worktree the ending task recorded and another program locked stays as it is and its record ends as "left locked", an end of its own: the user did not choose to keep it, and it is not removed. The task ends without a card. "Left locked" is not final: each start of the daemon tries again, and once the lock is gone the usual rules apply, removal when nothing is unsaved and the unsaved work card otherwise. The end of another task also removes it when it is unlocked and clean. If another open task works in the folder, the record ends as "handed over", locked or not.

## Consequences

Worktrees left by hand stay until the user removes them; they show in "alondra doctor". A worktree in use outside Alondra is never deleted, except a finished, unlocked subagent folder. A worktree left locked takes disk space until the first start, or the first end of another task, after its lock is gone; no timer watches it.

## Confirmation

`task-close.orphan-worktrees`.
