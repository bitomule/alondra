# A node stuck on what Alondra could not apply

How a task's lifecycle notices a node stuck on an event it could not apply, and recovers it.

## A node stuck on what Alondra could not apply
<!-- section: task-flow.contradiction-overview explains: task-flow.contradiction, decision:a-stopped-node-is-never-closed -->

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
