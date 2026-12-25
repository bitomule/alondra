+++
title = "A turn Codex cuts by itself goes on by its cause"
component = "task-flow"
+++

## Context

Codex can end a turn nobody interrupted: its automatic approval reviewer stops it, a server or a connection fails, or it reports the turn as interrupted and says nothing more. Alondra read all three as an interruption of the user, so the task stood paused until someone wrote to it.

## Decision

What Alondra does depends on the cause, read from the typed events of Codex. A stop of the approval reviewer is never tried again: the node is told what was refused. A cut nothing explains goes on at most 2 times in 10 minutes. A failure that passes goes on after 2 seconds, doubling up to 30, at most 5 times in a row. Past those limits the user decides on one card: Codex tries once more, or the task moves to Claude. An HTTP status of the 400s other than 408 is not a failure that passes, because the same request fails the same way again.

## Consequences

The user only hears about cuts Alondra could not get past. A retry may repeat work the cut turn had done, so every message that sends a node on tells it to check first. Carry on keeps the counts, so it buys one try and not three.

## Confirmation

`task-flow.codex-cut`.
