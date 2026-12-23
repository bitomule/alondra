+++
title = "A worktree moves by a checked copy, while no agent process has its task"
component = "worktree-volume"
+++

## Context

Tasks that were open when a worktree folder was configured kept their worktrees inside the repository, or in an earlier folder. The two places are usually different volumes, so a rename is not possible, and an agent process holds its folder as its working directory. Claude Code and Codex both resume a conversation by its id from another folder, measured with Claude Code 2.1.354 and Codex 0.163.0 with the original folder deleted.

## Decision

Alondra moves the worktree of an open task only while no agent process has the task, and closes a resting one to do it. A move is a full copy, uncommitted and ignored files included, compared file by file and by git's state with the original before git's record and the task's path change. The original is deleted last. No link is left in its place. A failure keeps the original, and the next change of the task tries again; no timer does.

## Consequences

A message that arrives during a move waits for it, seconds for a worktree of 1 GB. While it lasts, a move needs the space of the worktree twice. Tools that key their caches by path, as Bazel does with its output base, start from scratch in the new folder. The agent is told once that its folder changed, because its conversation names the old one.

## Confirmation

`worktree-volume.existing-worktrees`.
