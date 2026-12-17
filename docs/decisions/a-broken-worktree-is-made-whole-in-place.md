+++
id = "a-broken-worktree-is-made-whole-in-place"
title = "A task's folder that is no longer a worktree is made whole at its path, and its files are kept"
status = "accepted"
date = "2026-12-15"
supersedes = []
superseded_by = ""
+++

## Context

On 2026-12-15 Alondra released the worktrees of two waiting tasks while commands their nodes had handed to it still ran in them. Each build ended after the release and made the folder again with only its own links. The check before the next launch asked whether the folder existed, found it, and recorded it as the task's worktree, which git refused. Both tasks ended on a card for the user. Nothing in the log named the worktrees released.

## Decision

A worktree is released only when neither an agent nor a command of its task uses it and the node was told how its commands ended. The release logs the worktree, its task and the reason. Before a launch the question is whether the folder is a worktree, not whether it exists. One that is not is made whole at the same path: from git's own record when it is left, else from the task's branch. Files found in the folder are never deleted unless the branch has them equal. One that differs from the branch goes to `alondra-recovered/`, untracked, so the node sees it and a delivery cannot pass over it.

## Consequences

A task keeps its folder for as long as its commands run, about one checkout each. A folder broken by any program costs the task a checkout and no question. The node, not the user, decides about files that differ. A task's folder outside the places where Alondra keeps worktrees is never repaired.

## Confirmation

`task-close.broken-worktree` and `task-close.idle-worktree-release`.
