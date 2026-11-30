+++
id = "a-task-keeps-the-components-its-specs-touch"
title = "A task keeps the boundary and the other specs of each component its specs touch"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

The screens of a task's specs never read the worktree, so they show only what Alondra kept with the task. Alondra kept the changed files alone: a component's boundary showed only when the plan edited it, and nothing said which other specs the component already had.

## Decision

When a task's specs are proposed, edited or changed, Alondra keeps with them, for each component they touch, the component's boundary and the title and number of scenarios of up to 50 of its other specs, as the worktree holds them with the change over it. Approving keeps them with the approved specs. A task stored before this reads with none, and its screens say that the boundary was not kept.

## Consequences

A task's stored state grows by one boundary and up to 50 short lines per touched component. What the screens show is what was true when the specs were proposed or approved; a later change to the component in the repository does not reach an older task. The screens still draw after the worktree is gone.

## Confirmation

`task-flow.kept-components` and `task-specs-screen.map`.
