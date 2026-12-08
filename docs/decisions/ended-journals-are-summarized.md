+++
id = "ended-journals-are-summarized"
title = "An ended task's lifecycle can be rebuilt from its summary"
status = "accepted"
date = "2026-12-07"
supersedes = []
superseded_by = ""
+++

## Context

A task's lifecycle is rebuilt by replaying its journal of events from the start, and the store
refuses to delete any of them. Ended tasks hold most of the events, nearly all of them the
turn-by-turn facts of their node, and the domain database keeps them for good. The decision
`ended-tasks-live-on-disk` already settled that a journal is summarized 30 days after its task
ends; this one settles what the summary is and what it means for the lifecycle.

## Decision

Thirty days after a task was last done or cancelled, its events are replaced by one summary: the
final state of its lifecycle at the revision it reached, and, in order, the journal records read
again after a task ends (its admissions, the questions it kept, the doubts it resent and the last
failure a crash report explains). Only an ended lifecycle can be built from a summary, and only
the store's retention writes one. The store deletes an event only when a summary of its task
covers its revision. A summarized task reopens from its summary and its revisions go on from
there. The history of states and times, the metrics and the lasting record of each task are kept
apart from the journal and are not summarized.

## Consequences

The domain database shrinks by the size of those events and a start replays fewer of them. A
summarized journal can no longer be replayed event by event, and an exported report of a
summarized task lists only its events after the summary. A reopened summarized task goes on from
the same lifecycle state as if it had kept its events.

## Confirmation

`daemon-memory.history-summary`, all its scenarios.
