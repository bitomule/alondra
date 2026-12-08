+++
id = "an-idle-task-keeps-no-clean-worktree"
title = "An open task with no agent process running keeps no worktree whose work is all saved"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

A task keeps its worktree from its first launch until it ends. Tasks that wait for the user,
another task, room on the Mac or a place in the queue often run no agent process for hours, and
each held about 1 GB of checkout on the internal disk: dozens of them filled it.

## Decision

When Alondra closes the agent process of a task that stays open, it removes the task's worktree
folder if nothing in it is unsaved: no uncommitted or untracked files, and every commit on a
remote. The branch stays. Before the next launch, Alondra recreates the folder at the same path
from that branch, so the session resumes in the folder it was written from. A worktree with
anything unsaved stays untouched; Alondra never commits or pushes on the task's behalf.

## Consequences

An idle task costs no checkout space when its work is saved. The next launch pays one checkout.
Bazel's output base of that path is kept, so the first build after the launch stays incremental.
A task whose agent leaves work uncommitted keeps its worktree while it waits.

## Confirmation

`task-close.idle-worktree-release`.
