+++
id = "task-screens-name-things-by-title"
title = "Task screens name things by their title, never by an internal identifier"
status = "accepted"
date = "2026-11-29"
supersedes = []
superseded_by = ""
+++

## Context

The detail of a task showed the folder of its worktree (which is the task's id), a line saying
its node closed, another task's id inside a cancel reason, the branches of each pull request, a
commit hash as evidence, and two lines about the model, one of them with the model's raw id. These
are the words of Alondra's machinery, not of the person reading the screen, and the iPhone, the
Mac and the TUI showed them alike because the detail is built once for all of them.

## Decision

The task screens name things the way the user knows them: a task by its title, a pull request by
its number, title and state, a model by its name and effort, the project by its name. Folders,
task ids, node lifecycle lines that only say things went as expected, branches and commit hashes
are not shown there. The branch stays in the pull request's own view. The rule holds for every
client, because they share the screens.

## Consequences

The detail is shorter and reads the same on the three clients. Someone debugging a task finds
its folder, branch and commits from the command line or the pull request, not from the detail.
A new fact added to the task screens follows the same rule.

## Confirmation

The scenarios of task-screens.detail-without-internal-ids, task-screens.model-line and
task-screens.pull-request-rows check it on each client.
