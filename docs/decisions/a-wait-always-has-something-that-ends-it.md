+++
id = "a-wait-always-has-something-that-ends-it"
title = "A node's wait for another task always has something in the domain that ends it and tells the node"
status = "accepted"
date = "2026-12-03"
supersedes = []
superseded_by = ""
+++

## Context

A node validating the specs of a pull request waited for the task that fixed a validation round
with no exit. The wait was in the domain twice: the orchestrator made that task a dependency, and
the node declared it with wait_for_tasks. That task was then cancelled, although its pull request
had merged. Its declared wait was recorded as ended, but the node was not told, because the
dependency, which waits for work to land, still held the task. The orchestrator then took the
dependency away and gave its reason, which only reached the mission of a future launch. The
node's turn still read as a wait for a task, because the ended wait still named it, so it was
never seen as stopped. It slept for two and a half days with four more tasks behind it until it
was told by hand.

## Decision

A task waits for another only through the domain: a dependency or a wait declared with
wait_for_tasks (or post_merge_work with waits_for after its merge). Alondra never turns what a node
wrote into a wait. Every way such a wait ends tells the node of a started task in the same step:
the other task done, cancelled, or taken out of the dependencies by the orchestrator, whose reason
goes with it. A cancelled task never stays as a wait of a started task: Alondra takes it out by
itself, or, when another task continues it, moves the wait onto that task. A turn that ended
waiting for tasks of which none still holds an open wait is an empty turn: the node is woken with
what ended the wait, and its stops count as for any node that stops. A task not started keeps its
cancelled dependency until the orchestrator re-plans it.

## Consequences

No wait outlives what it waited for. The orchestrator no longer re-plans started tasks after a
cancel, and its reasons for changing dependencies reach the node. A notice never says that
nothing landed when the cancelled task's pull request merged. A state stored by 0.3.81 with a node
waiting for nothing, or a started task depending on a cancelled one, is repaired when it is read:
ended waits stay recorded as they are, and a new field decodes as empty from older data.

## Confirmation

`task-flow.task-wait`.
