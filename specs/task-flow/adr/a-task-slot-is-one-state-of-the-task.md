+++
title = "A task's working slot is one state of the task, changed only by its state machine"
component = "task-flow"
+++

## Context

On 2026-12-21, with version 0.3.102, whether a task held a slot or waited for one was computed in five places that disagreed: the admission gate's memory and its saved file, the reason the screens show, the domain's notion of a slot, the running commands and the liveness of the host. A grant was held until the domain stopped saying the task waited, never checked against a live host, so a task whose host exited before its turn counted as working for hours ("3 of 3 working" with one task working). Tasks read "waits for its turn" in states the gate never queued and only started when the user wrote to them. A task running commands while its node rested read "waiting" and did not appear among the working tasks.

## Decision

The slot is one state of the task, and only the task's state machine changes it. Of the slot itself the task stores one thing: since which revision it is its own. Whether the task uses its slot or lends it is never stored: it is read from the task's situation, the one every screen reads. A task that owns no slot and is owed a turn is in the queue, and stores since when it waits. The host of a task is a fact apart from its slot: the exit of the current host incarnation records that host dead in the same step, the exit of a host it replaced changes nothing, and neither takes the slot away. When Alondra starts, every host whose process is gone is recorded dead in one transition and no slot is taken away. The gate, the reason shown and every screen are derived from this state. The user decided on 2026-12-21 to move the slot into the domain as a single state, and on 2026-12-22 that a task that waits for them never loses its slot; when a task frees its slot is the decision `a-task-keeps-its-slot-until-it-ends-or-waits-for-a-task`.

## Consequences

A task cannot be stored as lending and using its slot at once, nor counted differently by the gate and the screens, so neither needs repair code. A slot may belong to a task with no live host: it counts as working only while something runs for it or Alondra owes it a step, and a task whose hosts keep failing stops counting when it reaches the state "cannot_start". The admission file stops being a source of truth: from its content of 0.3.102 only the time each task started waiting is read, and its grants give no slot. The change touches the domain, the gate, the reasons and the views at once.

## Confirmation

The scenarios of `task-flow.slot`, above all `one-state-everywhere`, a property test over generated histories.
