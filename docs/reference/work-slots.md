# Working slots

## A slot per working task
<!-- section: command-runs.slot-overview explains: command-runs.slot, decision:a-task-holds-its-slot-while-its-commands-run -->

The limit of simultaneous work (`max_working_nodes`) counts tasks. A task takes one slot while it
works: while its node runs a turn, while its own commands handed to Alondra with run_command run, or
both. Four commands of one task still take one slot. When the node ends its turn on its commands the
slot stays with the task; when the commands end, the node is woken with their outcome at once,
without queueing again.

A task without a slot is queued and waits for its turn with the state every queued task has
("Queued · waits for its turn"), whether what waits is a message for its node or a command. With the
same priority, the waiting work of a started task goes before the start of a new task; a higher
priority still goes first. A command that runs while its node is paused keeps the slot until it ends.
Lowering the limit cuts nothing that runs; new work waits until fewer tasks work than the new limit.

A task whose pull request merged may still have commands to run: the work it declared for after the
merge, or the cleanup Alondra asked its node for. They wait for a slot and take it as any other
command does. Its node's turns wait for no slot, so a message reaches it at once even while its
command waits.

The gate, the task list header and the working section of the task list share this one count.

## A task keeps its slot
<!-- section: task-flow.kept-slot-overview explains: task-flow.kept-slot, decision:a-task-keeps-its-slot-until-it-ends-or-waits-for-a-task -->

A task that got a slot owns it until it ends or waits for another task.

| What the task does | Its slot |
| --- | --- |
| A turn, its commands, continuous integration, a validation, a merge, a step Alondra takes for it | It uses it and counts as working |
| It waits for the user with nothing of its own running: a question, an action, a delivery to review | It lends it |
| Nobody can move it: a usage limit, a pause, the Mac's memory or disk, its provider's service | It lends it |
| It waits for another task, or it ended | It is free |

While a task lends its slot another one works. When the user answers, or what stopped it ends, the
task goes on at once, ahead of everything that waits, even if more tasks than the limit work for a
while. If its process had been closed it still needs room in memory and on the disk to open a new
one. The slot is then given back by the tasks that got theirs last: each keeps its turn and its
commands until they end, and what comes next for it waits in the queue. If the task that lent its slot
ends or waits for another task instead, the one that worked meanwhile keeps the slot.

A restart of Alondra takes no slot away.
