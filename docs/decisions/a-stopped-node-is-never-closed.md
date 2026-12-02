+++
id = "a-stopped-node-is-never-closed"
title = "A node that stops is told what it lacks, paused for the disk, and never closed"
status = "accepted"
date = "2026-11-28"
supersedes = []
superseded_by = ""
+++

## Context

A node whose turn ended with no result, no question and nothing it waited on was woken with the same generic reminder each time, and after a few wakes the orchestrator settled its case by closing the task. The close delivered the pull request for the node or, in a task in stages, opened one more validator round after another. Two real causes were behind those stops: a node that had registered its pull request did not know it still had to present it (#695), and a validator could not run its suites because the disk was full and said so only in its terminal. Other tools that run agents do not cancel for a stop either: they tell the agent exactly what is missing, or mark the run as blocked and tell the user.

## Decision

A stop is fixed, never closed. The wake names what the task lacks, read from its state (an open pull request not presented, a validation not recorded) and never from what the node wrote. A turn that ends while the disk has less room than one more build needs pauses the node for the disk, is not counted as a stop, and the same node resumes when there is room. The orchestrator settles a stall case only with an instruction; close is refused with stall_never_closes. Past the limit of stops, Alondra stops the node and the task waits for the user on one card with what it lacks and the node's last message, from which the user lets it go on, reviews the pull request as it is, or cancels. Only a cancel by the user or the orchestrator, on purpose, ends a task.

## Consequences

No validator, delivery or cancel follows from a stop. A node that runs out of disk loses no work and needs nobody. A stop the wakes do not fix reaches the user with its cause instead of being decided for them. Stall cases stored with the option to close still decode, and closing them is refused.

## Confirmation

`task-flow.stall` and the stall scenarios of `task-flow.cancel`.
