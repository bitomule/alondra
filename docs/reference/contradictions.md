# A node stuck on what Alondra could not apply

How a task's lifecycle notices a node stuck on an event it could not apply, and recovers it.

## A node stuck on what Alondra could not apply
<!-- section: node-contradiction.contradiction-overview explains: node-contradiction.contradiction, decision:a-stopped-node-is-never-closed -->

Every state of a task's lifecycle names the event that ends it, so Alondra never decides that a
node is stuck because time passed. A node is stuck when its lifecycle and what its provider
reported disagree: the provider ended a turn, but Alondra could not apply that end (the domain
refused it, the observation that held it was discarded, or the adapter could not read the
provider's result), so the lifecycle still holds the turn open.

What Alondra could not apply is recorded on the task's lifecycle, never only in a log. When it
contradicts the open turn, the lifecycle recovers on its own. The first time, it ends the turn and
wakes the node with what happened. The second time in a row, a host that resumes the same session
replaces the current one. The third time in a row, the orchestrator gets a stall case and settles
it like any stopped node. Any progress of the task in between (a turn the provider ended, a
question, work of the node's own, an input, a card or a delivery) starts the count again. The user
gets no card from this and is never asked to retry something Alondra can do alone, with one
exception every stopped node shares: once the orchestrator already had three cases about the task
since it last moved on, the next case goes to the user instead.

The case has no deadline either. When a turn of the orchestrator ends with the case unsettled,
the case goes back to it once as a reminder; when the turn that read that reminder ends with it
still unsettled, Alondra settles it itself and tells the node to go on. Only turns of the
orchestrator ending move it forward, never elapsed time.

## A host that says its own state
<!-- section: host-state.host-state-overview explains: host-state.host-state -->

A provider's host also says what it holds, as a fact like any other: whether a turn runs, how far
its native process got (not started, running, its stream ended, exited, or it failed to start), the
inputs it holds, the last inputs it was handed, the decisions it has open and whether it is idle.
It says so when it is handed an input, when a turn opens or ends, when its process starts, its
stream ends or it fails to start, as soon as its owner attaches to it (after a daemon restart too),
and when its owner asks with `report`, which Alondra does each time it records an event of the
provider it could not apply. A process that exits is told by the host's own last event, not by a new
state, and a decision that opens shows in the next state the host reports. Only a host that announces the `host_state` capability is asked: a host started by an
earlier release keeps working as before.

When that state contradicts the task's lifecycle, the lifecycle recovers by that fact alone, with
the same count of contradictions in a row. A host that runs no turn while the lifecycle holds one
open has that turn ended and the node woken. An input the host says it was handed and no longer
holds goes again with the same text under a new id. A native process that never got ready, a
stream that ended in the middle of a turn, or a process that exited while it worked gets a new host
that resumes the session. A host adopted after a restart whose storage is marked uncertain is
replaced the same way. A second contradiction in a row gives the node a new host, and a third one
gives the orchestrator a stall case. A process that exits after the user asked to stop its turn is
what the lifecycle waits for, never a contradiction, and nor is what a host says once the
lifecycle asked for a new one to replace it. Claude's host now ends with its session, as
Codex's does, so a session that ended leaves no host behind holding nothing.
