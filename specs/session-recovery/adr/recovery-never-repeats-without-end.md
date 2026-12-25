+++
title = "The recovery of a session never repeats without end: new sessions and takeovers are counted, and only a proved session sets the count back"
component = "session-recovery"
+++

## Context

On 2026-12-25 a task got a new session every 15 minutes, 6 times in a row, with nothing to stop it. Its node had asked the user a blocking question, so the admission gate kept every other message for it until the answer. The clock that gives up silent hosts did not know of that hold: it read the kept message as handed, stopped a healthy host every 300 seconds and counted a failure. After 3 failures a new session started, ran the turn it starts with, and that result set every count back to 0. The new session was also told to go on, because the question belonged to an earlier session of the task, and that message was kept back in turn. Separately, taking over a live host that says its native process was lost ends it and looks again by calling itself, with no limit and nothing in the log, until the stack of the service overflows.

## Decision

Only an input that was handed to a host can make it silent: a message kept back for the user's answer has no deadline. A blocking question of any session of a task is what the task waits for. New sessions that replace one that could not go on are counted across sessions, whatever the cause; the turn a session starts with does not set that count back, and the result of a later turn does. After 2 new sessions in a row the next loss puts the task in the state "cannot_start". Trying again on one of the events of `a-host-never-ends-silent` allows one more. A takeover ends a live host at most once: finding it lost again is a failed takeover, counted among the failures in a row. Each attempt is written in the log with its number and cause.

## Consequences

A message for a task that waits for the user's answer is read with that answer, not before. A task whose sessions never go on stops after at most 9 failed hosts instead of never. The failure is visible as the state "cannot_start" and the orchestrator's case, with no card for the user, as `a-host-never-ends-silent` decided. State stored by earlier versions reads as 0 new sessions in a row.

## Confirmation

`session-recovery.bounded-recovery`.
