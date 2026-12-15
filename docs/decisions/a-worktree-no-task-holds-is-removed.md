+++
id = "a-worktree-no-task-holds-is-removed"
title = "A worktree no task holds goes when nothing in it would be lost"
status = "accepted"
date = "2026-12-14"
supersedes = []
superseded_by = ""
+++

## Context

Subagents and old tasks leave worktrees under `.claude/worktrees/` that no task records and no task is named after. Nothing ever removed them, about 1 GB each.

## Decision

At each start of the daemon and when a task ends, Alondra removes a worktree under `.claude/worktrees/` of a known project that no open task holds, when it is unlocked, has no uncommitted or untracked file and every commit is in the default branch or on a remote. The branch stays.

## Consequences

This also removes a clean, published, unlocked worktree the user made by hand in that folder, with the files git ignores in it, even if a session they started themselves is in it. A worktree elsewhere is never touched.

## Confirmation

`task-close.orphan-worktrees`.
