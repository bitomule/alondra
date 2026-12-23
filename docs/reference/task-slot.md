# A task's working slot

How the limit of simultaneous work decides who works, and what the screens show about it. The
specs under `specs/task-flow/` are the source of truth; where this page disagrees with one, the
spec wins.

## One state for the slot
<!-- section: task-flow.slot-overview explains: task-flow.slot, decision:a-task-slot-is-one-state-of-the-task -->

Each task has one slot state: it owns a slot (since when), it waits in the queue for one (since
when), or neither. Only the task's state machine changes that state. Whether a task that owns a slot
uses it or lends it is not stored: it is read from what the task is doing, the same situation every
screen shows. The admission gate, the reason the task shows ("espera su turno", "ejecutando …") and
every screen read this, so the count of working tasks is the same everywhere.

The count, each task's position, the next task and the groups of the gate's log come from one reading
of the gate. Every task in the queue shows its position, from 1 to the total, also a delivered one
that cleans up before closing; the task in position 1 is the next one. The tasks in the queue are
listed in that order, ahead of those that wait for something else. A paused task has no position and
is never next. In the gate's log a task that counts as working is named only there, even with a card
open for the user.

A task the user answers goes on at once, so more tasks than the limit may work for a while. The slots
then read as all taken, and the rest apart: "5 de 5 huecos ocupados · 1 más que volvió de tu
respuesta", or "… que volvió de una pausa". When the limit was lowered, the causes differ or Alondra
restarted meanwhile, it reads "1 más hasta que haga una pausa".

A host that ends, even before taking its turn, is recorded dead in the same step and never counts as
a live one; the task keeps its slot and its next host takes the input still owed, without queueing.
The late exit of a host that was replaced changes nothing. A task that waits for the user lends its
slot: it does not count as working and is not in the queue, even when a message for it is recorded. A
task whose commands run is working and shows what it runs, even while its node rests or waits for
another task. When Alondra starts, it records in one step every host whose process is gone, and takes
no slot away. From the admission file written by 0.3.102 only the time each task started waiting is
read; its grants give no slot.
