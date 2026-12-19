# Working slots

## A slot per working task
<!-- section: command-runs.slot-overview explains: command-runs.slot, decision:a-task-holds-its-slot-while-its-commands-run -->

The limit of simultaneous work (`max_working_nodes`) counts tasks. A task takes one slot while it
works: while its node runs a turn, while its own commands handed to Alondra with run_command run, or
both. Four commands of one task still take one slot. When the node ends its turn on its commands the
slot stays with the task; when the commands end, the node is woken with their outcome at once,
without queueing again. The slot is freed when the task stops working: its node ends a turn with no
command running, or it waits for the user, another task, or anything else that does not move.

A task without a slot is queued and waits for its turn with the state every queued task has
("Queued · waits for its turn"), whether what waits is a message for its node or a command. With the
same priority, the waiting work of a started task goes before the start of a new task; a higher
priority still goes first. A command that runs while its node is paused keeps the slot until it ends.
When Alondra restarts, the commands it cut free their slot, and the turn that tells the node goes
through the queue like any other. Lowering the limit cuts nothing that runs; new work waits until
fewer tasks work than the new limit.

The gate, the task list header and the working section of the task list share this one count.
