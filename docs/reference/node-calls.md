# A node's calls to Alondra

How Alondra answers the calls a node's MCP server sends, and what that server does when an answer is
slow or lost.

## How a validation call is answered
<!-- section: node-calls.validation-calls-overview explains: node-calls.validation-calls, decision:a-validation-call-is-answered-within-the-wait -->

record_validation and ready_for_validation need Alondra to read the task's commit with git, which can
be slow on a busy Mac. Alondra answers each within 20 seconds: with its outcome, or with
`validation_pending`, which means nothing is recorded yet. The work goes on even when the node stops
waiting. The same call sent again by the same node, with the same arguments, joins the work under way
and gets its outcome, so a judgment is never recorded twice. The reading runs apart from the workers
that store every node's cards, so it never holds them back.

What the answer to ready_for_validation tells the agent to do next depends on who validates. In a
task in stages a validator takes the work over, so the implementer ends its turn. In a task
without stages the agent validates the round itself: it is told to run and record each check and
then deliver, and never to end its turn waiting for another agent.

## How the MCP server sends a validation call again
<!-- section: node-calls.resends-overview explains: node-calls.resends -->

The node's MCP server sends a validation call up to three times while its answer is lost or says
`validation_pending`, then tells the agent once what happened: the outcome, a refusal, or that
Alondra may not have it yet and that sending the same call again is safe. A refusal is never sent
again.

## What the handling of the calls may reach
<!-- section: node-calls.boundary-overview explains: node-calls.boundary, boundary:node-calls -->

The component owns the daemon's domain API, the joining of slow calls and the node's MCP server. It
reads a task's commits for a validation only through the task flow, the only component it depends
on. Its tests run in two suites: the daemon's and the MCP server's.

## Missions for new tasks
<!-- section: node-calls.task-missions-overview explains: node-calls.task-missions, decision:explicit-task-missions -->

Creating a task starts a node, a worktree and its own validation. Its mission must contain at
least two non-empty lines explaining the coherent work and how it will be verified. An absent,
blank or one-line mission is refused with `task_mission_required` on `launch.mission`, with a
message asking the orchestrator to supply those lines and fold related findings into open work.
The same rule applies when a suggestion becomes a task, including phase tasks, continuations
and independent reviewers. Both LF and CRLF line endings are accepted.

This is a structural check, not an assessment of the mission's quality. It infers no file or
area ownership from prose. Launch plans already stored by older versions can still have their
choices validated and be prepared for reopening without adding a mission.
