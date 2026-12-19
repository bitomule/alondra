+++
id = "a-task-holds-its-slot-while-its-commands-run"
title = "A task holds its working slot while its commands run"
status = "accepted"
date = "2026-12-18"
supersedes = []
superseded_by = ""
+++

## Context

The limit of simultaneous work counted only tasks whose node ran a turn. A node that handed its build or test suite to Alondra with run_command ended its turn and freed its slot, so the gate started another task while the command still ran. On 2026-12-18 at 07:40 three nodes were active while twenty tasks ran commands at once, most of them whole spec suites; the machine's Bazel queue held 25 jobs, each build waited 36 to 60 minutes in it, swap used 12.25 of 13.96 GB, and the apps showed 15 tasks working.

## Decision

Slots belong to tasks. A task takes one slot while its node runs a turn or while any of its own commands run, however many. The slot passes from the turn to its commands and back to the turn that reads their outcome without queueing again. A command of a task that holds no slot waits in the same queue as any other turn, with the existing waiting state, and starts when the task gets a slot. With the same priority, the waiting work of a started task goes before the start of a new task. Every command counts the same: Alondra never reads what a command does from its text, and the machine's Bazel queue knows nothing of releases or tasks. The user decided on 2026-12-18 that slots are per task, that a running command counts like an agent, that there is no special priority for releases and no new state, that the slot is kept without interruption between the turn and its commands, and that started work goes before new starts.

## Consequences

At most the limit's number of tasks feed the Bazel queue at once, so the queue's wait shortens and fewer tasks are in flight. A task that waits for its turn now also waits while other tasks' commands run. Work already running is never cut when the slots fill or the limit is lowered.

## Confirmation

The scenarios of "command-runs.slot", and the wait in the Bazel queue and the merged pull requests per day measured 24 hours after the release, against the baseline of 2026-12-18 (36 to 60 minutes of wait per build).
