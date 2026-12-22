+++
title = "A task keeps its working slot until it ends or waits for another task"
component = "task-flow"
+++

## Context

A task gave its working slot up each time its turn ended on something other than a running command,
and queued again for the next turn. On 2026-12-22, from 07:00 to 10:15, 11 different tasks went
through 3 slots and none of the tasks in focus ended. Each task that came back also paid for its
session again once the provider's prompt cache had expired. The gate counted 4 of 3 working at
times, because work that goes on by itself was not in its count when it gave the slot away.

## Decision

A slot belongs to the task that got it until the task ends or waits for another task. The task
stores only that the slot is its own and since which revision. Whether it uses the slot or lends it
is never stored: it is read from the task's situation, the one every screen reads. A task uses its
slot while the task or Alondra does something for it, continuous integration and the merge included.
It lends it while it waits for the user or nobody can move it. A task that lent its slot goes on at
once, ahead of the queue and over the limit if needed. No loan is recorded either: with more tasks
working than the limit, the tasks that own a slot beyond the limit, from the oldest owner, give it
back at their next pause.

## Consequences

More tasks than the limit work for a while after the user answers several at once; memory and disk
still hold a task that needs a new process. A task that Alondra leaves stuck in a step of its own
holds its slot until that step ends. A restart of Alondra, an update included, takes no slot away.
Lowering the limit takes effect as the newest owners pause.

## Confirmation

The scenarios of `task-flow.kept-slot`, and, with the released version, two hours of the gate's log:
how many different tasks go through the slots and how many tasks in focus end, against the 11 tasks
and none ended of 2026-12-22.
