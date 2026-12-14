# What a running task waits for

## Every running task says what it does
<!-- section: task-flow.declared-wait-overview explains: task-flow.declared-wait, decision:a-running-task-always-says-what-it-waits-for -->

A task in progress reads as running together with one reason. Either its node works, its own
commands run (run_command), or the task waits for room on the disk, for free memory, for its turn in
the admission gate, for its account's usage limit, for the provider's API, for other tasks it
declared, for a step Alondra owes it, or it is paused by the user. When the host of a task rests with
nothing in it, the task keeps the reason it rested for. A running task with no host and no reason
cannot be built, and the machine model checks that on every history it generates.

A task whose commands run is working, even when its host rests: the TUI and the apps show it in the
working section with the command as the node gave it and when it started ("Running · running
`<command>` · since 10:42", or "running 2 commands" and the first one). Alondra does not tell a
command queued outside it from one that runs, and never reads what the command does from its text.
Waiting is only for what does not move: its turn, the disk or memory Alondra holds it for, other
tasks, the usage limit, the provider's API, a step of Alondra, or the user.

The reason is stored with the task and reaches the command line, the TUI and the apps from the same
row of the read index. A row stored before the reason existed reads the reason its lifecycle gives.

## A message for a task that waits
<!-- section: task-flow.held-input-overview explains: task-flow.held-input -->

A message told to a waiting task is kept and handed exactly once, first, on its next turn. While the
admission gate holds the turn for the disk, memory or a slot, no host starts for the task: the host
starts when the gate gives the turn, and is not closed while it holds a message it has not handed.
A message that arrives while a resting host closes goes to the next host.

The command line answers with the wait it is kept for: room on the disk, free memory, the usage
limit, its turn. It asks the user to resume the task only when the user paused it.

## Room on the disk wakes the tasks that wait for it
<!-- section: disk-gate.room-wakes-overview explains: disk-gate.room-wakes -->

A task whose turn the disk held waits with the reason "disk", whether or not its host rested and
whether or not a message waits for it. The reading of the disk that finds room again above its floor
and margin is the event that ends the wait: the tasks that waited get their turn in the order they
waited, as far as the room goes, each with a host. A task that rested with nothing pending is handed
the line that says the disk had no room and it can run again what was cut. A task with a message
pending is handed that message instead, first and once, with no extra line: nothing of it was cut.
While the readings find no room, nothing starts. A restart keeps the wait, and the first reading
with room after it ends it.
