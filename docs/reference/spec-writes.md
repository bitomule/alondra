# Writing approved specs

How Alondra puts the spec files the user approved into a task's worktree. The specs under
`specs/spec-writes/` are the source of truth; where this page disagrees with one, the spec wins.

## When Alondra writes approved specs
<!-- section: spec-writes.overview explains: spec-writes.writes, spec-writes.boundary, boundary:spec-writes -->

When the user approves a plan with specs, a change of the specs or a lasting decision, Alondra owes
the task's worktree the approved files. It writes them only while no agent of the task works: no
turn runs and no message was handed to its agent, so it never changes files under an agent that is
editing or committing.

An agent's turn usually ends with a message already queued for it, such as the reminder that the
turn ended with nothing delivered or that a pull request is still not presented. Such a message
waits while approved files are owed: Alondra writes them first and then lets the queued messages
through, together with the one that tells the agent to commit the files exactly as they are.
Before, the queued message reached the agent first and the files waited for a rest that never came:
one task waited two hours and a half for its specs while its agent presented the same plan again.

A task that rests while the user decides may have had its folder released. Alondra makes the folder
again, at the same path and on the same branch, before it writes, and the message to commit the files
wakes the agent. A folder that still has approved files to receive is not released.

If writing the files fails, for instance because the disk is full, the daemon's log says why and
the agent gets its messages anyway: a task never stays stopped waiting for Alondra. Validation stays
refused until the files are written.

The writer decides with the rules of the task flow, the only component it depends on, and writes
through the domain's worktree port.
