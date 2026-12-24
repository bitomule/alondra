+++
title = "An ended task keeps only the worktrees the user chose to keep, and one another program locked while the lock lasts"
component = "task-close"
+++

## Context

Two gaps left worktrees on disk after their tasks ended. Answering "Leave it open" on the card of a close that failed marked the worktree as the user's for good, and only cancelled tasks were swept again later. And worktrees an agent created with git, outside Alondra's tools, were never recorded, so the close never saw them.

## Decision

Every end of a task (delivered, cancelled, archived, ended without an agent) releases every worktree the task holds: the ones Alondra recorded and the ones found by listing the worktrees of the known projects and of the repositories of the task's pull requests, by the task's folder name or by the head branch of one of its pull requests. A worktree with nothing unsaved is removed. One with unsaved work goes to one card per task, and only answering it with keeping the worktree leaves it on disk for good. One another program locked is left as it is, without a card, until its lock is gone, as `only-an-ended-tasks-worktree-is-removed` says. "Leave it open" keeps the session, never the worktree. Each start of the daemon applies the same release to every done or cancelled task.

## Consequences

A worktree on disk belongs to a live task, was kept on purpose or is locked by another program. A close lists the worktrees of each known repository once. The start of the daemon removes the leftovers older versions left, and may raise one card per task with unsaved work.

## Confirmation

`task-close.worktree-removal`, `task-close.unrecorded-worktrees` and `task-close.startup-sweep`.
