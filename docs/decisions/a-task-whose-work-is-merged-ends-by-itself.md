+++
id = "a-task-whose-work-is-merged-ends-by-itself"
title = "A paused or waiting task whose pull requests are all merged ends by itself"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

A task closed by itself only after it presented a final result. A task that was paused or waiting when its pull request was merged stayed open for days or weeks, held its worktree, and counted as live work in every list. A weekly worktree audit then took those worktrees for safe to delete.

## Decision

When Alondra observes the merge of the last open pull request of a task that is paused or waiting, with at least one merged, the task ends as delivered: its open cards are withdrawn and its worktrees are released. The daemon's start applies the same rule to tasks already in that state. A task whose agent is in a turn only gets the merged notice. A task that declared work after the merge keeps waiting for it. A task with points of its approved plan still unproven asks the user once whether to close or resume. Nothing of this runs on a timer.

## Consequences

Tasks with nothing left to do stop piling up as paused. A task with no pull request never ends this way, even when its branch has no commits of its own: there is no merged work to call delivered.

## Confirmation

`task-close.merged-work`.
