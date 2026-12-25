# Turns Codex cuts by itself

What Alondra does when Codex ends a task's turn and nobody asked it to.

## A turn Codex cut by itself
<!-- section: task-flow.codex-cut-overview explains: task-flow.codex-cut, decision:a-cut-codex-turn-goes-on-by-its-cause -->

Codex can end a turn that neither the user nor Alondra interrupted. Alondra looks at the events
Codex sent to know why, and acts on the cause.

If Codex's automatic approval reviewer stopped the turn, trying again would be refused again. The
node is told which actions were refused and goes on another way, or asks the user when only they can
allow one. The user gets no card for the stop itself.

If nothing explains the cut, the node goes on in the same conversation, told to check what was
already done first. That happens at most twice in 10 minutes.

If the turn ended on a failure that passes by itself, such as an overloaded server or a dropped
connection, the node goes on after 2 seconds, then 4, 8, 16 and 30. Meanwhile the task says that it
waits for Codex and retries by itself.

Past those limits the user gets one card with two options: Carry on, which tries Codex once more,
and Move to Claude, which goes on with the task on a Claude account that can take it. The second one
only appears when a Claude account is signed in.
