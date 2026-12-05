# Changes asked for on a task's specs

How the user asks the agent for changes element by element. The specs
`task-flow.requested-changes` and `task-specs-screen.requested-changes` are the source of truth;
where this page disagrees with one, the spec wins.

## Asking for changes element by element
<!-- section: requested-changes-overview explains: task-flow.requested-changes, task-specs-screen.requested-changes, decision:requested-changes-wait-in-alondra -->

While a plan or a final delivery waits, c on any node of its map, or on a passage of the card's
own text, asks the agent for a change there. The change waits in Alondra, shown on its node and
listed in the summary, so it survives closing the terminal and every client sees it. s sends every
waiting change at once, after asking, as the card's request for changes: one answer, each change
with what it is about. Approving with changes still unsent asks whether to send them instead or to
approve and drop them.

A new plan of the same task keeps the waiting changes. One whose element the new proposal dropped
stays, marked as gone, with the title it had. A task holds at most 100 waiting changes of at most
4,000 characters each, and drops them when it ends. A sending that arrives twice answers once.
