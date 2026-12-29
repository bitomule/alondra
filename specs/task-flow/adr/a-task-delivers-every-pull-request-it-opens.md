+++
title = "A task delivers every pull request it opens, in any repository"
component = "delivered-prs"
+++

## Context

A task in stages opened nine stacked pull requests in another repository it needed. It could not deliver them, because a task in stages delivered pull requests of its own repository only, and a second task created for that repository could not register them, because a live task owned them. Nobody could deliver them and none reached the user.

Later a task in stages stacked its pull requests in its own repository. It could deliver neither the stack, because each pull request had to target the base branch, nor the lowest one alone, because every open pull request had to go in the same delivery.

## Decision

The task that opens a pull request owns it and delivers it, in any repository, with or without stages. Alondra reads the commit of a pull request of another repository in the task's worktree of that repository; when that commit turns specs on, its suites must have passed there. Ownership between live tasks still moves only through a continuation: the user decided on 14 December that there is no explicit handover between live tasks.

A pull request of a task in stages may target the branch of another open or merged pull request of the same task and repository. A delivery carries every open pull request of the task, except those stacked above the ones the agent names by their commit: the user decided on 24 December that a task may deliver the lower ones and leave out only the ones above. The task stays open with those until they are delivered or closed.

## Consequences

Every open pull request has an owner that can deliver it. A task that opens a pull request elsewhere keeps a worktree of that repository until it delivers. A refusal to register a pull request a live task owns names that task, so the orchestrator sends the work there instead of creating another task for it. The finished bottom of a stack merges without waiting for the rest.

## Confirmation

`task-flow.other-repository-prs`, `task-flow.own-stack`.
