+++
id = "ended-tasks-live-on-disk"
title = "The daemon keeps live tasks in memory and ended tasks on disk"
status = "accepted"
date = "2026-12-05"
supersedes = []
superseded_by = ""
+++

## Context

The daemon loaded the whole domain at start and kept it in memory for good: every event of every
task's journal, every card and every validation, for tasks that ended weeks ago. After two days a
HOME with 2,300 tasks, 94% of them ended, held 1.7 GB of live heap in 11.4 million allocations,
and each command copied the whole domain before applying it, so the daemon peaked at 3.8 GB.
The domain database reached 1.5 GB, a third of it saved tool outputs nobody reads after a task
ends.

## Decision

The daemon keeps in memory what running tasks need and a summary of each ended task. What an
ended task holds beyond that stays on disk and is read when someone opens it or the task is
reopened. A command allocates in proportion to what it changes, never a copy of the whole domain.
The saved tool outputs of a task go 7 days after it ends. The journal of a task ended more than 30
days ago is summarized on disk to its final state and its times in each state. On a HOME of
realistic size (2,300 tasks, 60 running) the daemon keeps at most 64 MB allocated at rest, and
seven simulated days of traffic grow that by at most 4 MB.

## Consequences

Memory no longer grows with history, only with the work in progress. Opening an ended task reads
the disk. A task reopened more than 7 days after it ended starts without its saved tool outputs.
A journal summarized after 30 days can no longer be replayed event by event. The work ships in
three steps: the journals, command copies and tool outputs first; the cards and validations of
ended tasks with the 64 MB check second; the 30-day summary third, each with its own specs.

## Confirmation

`daemon-memory.measure`, `daemon-memory.command-cost`, `daemon-memory.ended-journals` and
`daemon-memory.context-retention`, all their scenarios; the later steps add the 64 MB budget, the
seven-day growth check and the 30-day summary as their own scenarios.
