+++
id = "a-task-delivers-every-pull-request-it-opens"
title = "A task delivers every pull request it opens, in any repository"
status = "accepted"
date = "2026-12-14"
supersedes = []
superseded_by = ""
+++

## Context

A task in stages opened nine stacked pull requests in another repository it needed. It could not deliver them, because a task in stages delivered pull requests of its own repository only, and a second task created for that repository could not register them, because a live task owned them. Nobody could deliver them and none reached the user.

## Decision

The task that opens a pull request owns it and delivers it, in any repository, with or without stages. Alondra reads the commit of a pull request of another repository in the task's worktree of that repository; when that commit turns specs on, its suites must have passed there. Ownership between live tasks still moves only through a continuation: the user decided on 14 December that there is no explicit handover between live tasks.

## Consequences

Every open pull request has an owner that can deliver it. A task that opens a pull request elsewhere keeps a worktree of that repository until it delivers. A refusal to register a pull request a live task owns names that task, so the orchestrator sends the work there instead of creating another task for it.

## Confirmation

`task-flow.other-repository-prs`.
