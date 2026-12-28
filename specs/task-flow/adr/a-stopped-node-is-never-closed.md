+++
title = "A node that stops is told what it lacks, waits for the disk only when it says so, and is never closed"
component = "host-state"
+++

## Context

A node whose turn ended with no result, no question and nothing it waited on was woken with the same generic reminder each time, and after a few wakes the orchestrator settled its case by closing the task. The close delivered the pull request for the node or, in a task in stages, opened one more validator round after another. Two real causes were behind those stops: a node that had registered its pull request did not know it still had to present it (#695), and a validator could not run its suites because the disk was full and said so only in its terminal. Other tools that run agents do not cancel for a stop either: they tell the agent exactly what is missing, or mark the run as blocked and tell the user.

Alondra first answered the second cause by assuming it: any such turn that ended while the disk was short of room for one more build left the node waiting for the disk, with no reminder. A node whose plan the user had sent back ended its turn waiting for the user with no card in front of them. The disk was short, so the task slept for hours as if it waited for the Mac, and only moved when the user wrote to it. The assumption was made 339 times in 126 tasks, with nothing to tell the stops the disk caused from the others.

## Decision

A stop is fixed, never closed. The wake names what the task lacks, read from its state (an open pull request not presented, a validation not recorded, a plan sent back and not presented again) and never from what the node wrote. A short disk never explains a stop: the node is woken at once and the stop is counted, and the wake adds that the disk is short and that a node it stopped says so with wait_for_machine. Only that call makes a node wait for the disk, and the same node resumes when there is room. The orchestrator settles a stall case only with an instruction; close is refused with stall_never_closes. Past the limit of stops, Alondra stops the node and the task waits for the user on one card with what it lacks and the node's last message, from which the user lets it go on, reviews the pull request as it is, or cancels. Only a cancel by the user or the orchestrator, on purpose, ends a task.

## Consequences

No validator, delivery or cancel follows from a stop. A node the disk stopped that does not say so costs one more short turn, in which it says it. A stop the wakes do not fix reaches the user with its cause instead of being decided for them, also while the disk is short. The admission gate still holds turns on its own when the disk is under its floor: that is a measure of Alondra, not a guess about the node. Stall cases stored with the option to close still decode, and closing them is refused. Waits for the disk that an older version assumed still decode, and their nodes are woken.

## Confirmation

`task-flow.stall` and the stall scenarios of `task-flow.cancel`.
