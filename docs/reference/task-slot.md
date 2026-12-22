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

A host that ends, even before taking its turn, is recorded dead in the same step and never counts as
a live one; the task keeps its slot and its next host takes the input still owed, without queueing.
The late exit of a host that was replaced changes nothing. A task that waits for the user lends its
slot: it does not count as working and is not in the queue, even when a message for it is recorded. A
task whose commands run is working and shows what it runs, even while its node rests or waits for
another task. When Alondra starts, it records in one step every host whose process is gone, and takes
no slot away. From the admission file written by 0.3.102 only the time each task started waiting is
read; its grants give no slot.
