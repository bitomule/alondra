# Whose a card is

## A node's card belongs to its task
<!-- section: task-ownership.card-owner-overview explains: task-ownership.card-owner, decision:a-node-card-belongs-to-its-task -->

A task can go on in a new session: after a refused launch, a change of account or a stage handover.
A card any of its sessions wrote for the user is the task's. The session that holds the task now
lists it with open_cards, withdraws it and replaces it as if it had written it, and is held to the
rules it puts on its author: while it waits as a blocking question, a new blocking question must
replace it, and when the user asks to clarify it, the request reaches the session that holds the
task now, whose next card must settle it.

A blocking question an earlier session asked the orchestrator is the task's too. When the session
that holds the task now rests on it, the task waits for the orchestrator, nobody tells the session
to go on, and the answer reaches it once.

A final result is refused while any question of the task waits for the user, whichever session
asked it. The session that delivers holds the task, so it can always withdraw such a card first.

Between tasks nothing changes: a session of another task neither lists, withdraws nor replaces the
card. A node never withdraws a card the orchestrator or Alondra wrote, and the orchestrator never
withdraws a node's card: it asks the task's node to.
