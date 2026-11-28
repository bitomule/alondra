+++
id = "a-cancelled-task-closes-its-open-pull-request"
title = "A task the orchestrator cancels closes its undelivered pull request"
status = "accepted"
date = "2026-11-28"
supersedes = []
superseded_by = ""
+++

## Context

When the orchestrator cancelled a task whose pull request was open, Alondra did not cancel the task: the cancel delivered the pull request to the user instead. In a task in stages that delivery waits for its validation, so the cancel opened another validator round and answered as if it had worked. The task kept running and got a new validator after each cancel, while only the user's cancel ended it.

## Decision

A cancel by the orchestrator ends the task as the user's cancel does: an open pull request the task has not delivered is closed on GitHub with the comment "Cancelled in Alondra: <title>", the change of role the task owes or has started is dropped, and its agent is stopped. A pull request the task already delivered waits for the user: the cancel is refused with open_pr_delivered. A cancel is always on purpose: a node that stops is never cancelled for it (`a-stopped-node-is-never-closed`).

## Consequences

The orchestrator can always stop a task whose pull request the user has not seen. Work on the branch stays on GitHub and the pull request can be reopened. A cancel never raises a delivery card, so an unvalidated pull request never reaches the user through a cancel.

## Confirmation

`task-flow.cancel`.
