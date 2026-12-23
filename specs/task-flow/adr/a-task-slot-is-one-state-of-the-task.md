+++
title = "A task's working slot is one state of the task, changed only by its state machine"
component = "task-flow"
+++

## Context

On 2026-12-21, with version 0.3.102, whether a task held a slot or waited for one was computed in five places that disagreed: the admission gate's memory and its saved file, the reason the screens show, the domain's notion of a slot, the running commands and the liveness of the host. A grant was held until the domain stopped saying the task waited, never checked against a live host, so a task whose host exited before its turn counted as working for hours ("3 of 3 working" with one task working). Tasks read "waits for its turn" in states the gate never queued and only started when the user wrote to them. A task running commands while its node rested read "waiting" and did not appear among the working tasks.

On 2026-12-23, with version 0.3.107, the gate's log named two tasks both as working and as waiting on the user, the first row of the waiting tasks read the second position of 88 while a delivered task that was next in the queue showed no position, and the slots read "6 of 5" taken.

## Decision

The slot is one state of the task, and only the task's state machine changes it. Of the slot itself the task stores one thing: since which revision it is its own. Whether the task uses its slot or lends it is never stored: it is read from the task's situation, the one every screen reads. A task that owns no slot and is owed a turn is in the queue, and stores since when it waits. The host of a task is a fact apart from its slot: the exit of the current host incarnation records that host dead in the same step, the exit of a host it replaced changes nothing, and neither takes the slot away. When Alondra starts, every host whose process is gone is recorded dead in one transition and no slot is taken away. The gate, the reason shown and every screen are derived from this state. The user decided on 2026-12-21 to move the slot into the domain as a single state, and on 2026-12-22 that a task that waits for them never loses its slot; when a task frees its slot is the decision `a-task-keeps-its-slot-until-it-ends-or-waits-for-a-task`.

The count, the positions, the next task and the groups of the gate's log come from one reading of the gate, never from a second calculation. The next task is the one in position 1. A task in the queue has one position whatever its situation, and a task the user paused has none. A task that counts as working is named only as working, even with a card open. The user decided on 2026-12-23 that a task they answer still goes on at once with every slot taken, and that the tasks beyond the limit are read apart: the slots read "5 of 5" and then how many more work and why.

## Consequences

A task cannot be stored as lending and using its slot at once, nor counted differently by the gate and the screens, so neither needs repair code. A slot may belong to a task with no live host: it counts as working only while something runs for it or Alondra owes it a step, and a task whose hosts keep failing stops counting when it reaches the state "cannot_start". The admission file stops being a source of truth: from its content of 0.3.102 only the time each task started waiting is read, and its grants give no slot. The change touches the domain, the gate, the reasons and the views at once.

Why tasks work beyond the limit is not stored: it is named only while Alondra knows that all of them came back from an answer, or all from a pause. With mixed causes, a lowered limit or after a restart, the text says only that they work until their next pause.

## Confirmation

The scenarios of `task-flow.slot`, above all `one-state-everywhere`, a property test over generated histories.
