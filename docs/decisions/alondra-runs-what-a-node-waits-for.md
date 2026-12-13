+++
id = "alondra-runs-what-a-node-waits-for"
title = "Alondra runs the commands a node waits for and wakes it once"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

Builds and test suites wait 15 to 20 minutes in the machine's Bazel queue. Nodes spent that wait in turns of sleep, until, tail and grep, and each turn re-read the whole conversation: 254 such turns cost 52 million tokens in one measurement. Starting the command in the background and waiting for its notification still leaves the command inside the node's process, which dies when the node is paused.

## Decision

A node hands its long commands to Alondra with run_command: 1 to 4 commands at a time, at most 4 running per task, each with a time limit of 1 to 240 minutes (120 by default), run without a shell in the task's worktree. The node ends its turn; Alondra wakes it once, when the last command ends, with every command's exit code, duration, the last 200 lines (at most 16 KB) and the path of its whole output under .scratch/runs/. A command keeps running while its node is paused, and its outcome waits for the node to resume. Alondra stops a task's commands when the task is cancelled or closed, and when Alondra itself restarts, telling the node to run them again. The user decided on 2026-12-08 that commands go on through a pause and stop when the task closes, and that several commands wake the node once.

## Consequences

A wait costs the node one turn to start and one to read the outcome, however long the queue. A command that outlives a restart of Alondra is lost and run again. Alondra does not decide what goes through the Bazel queue: the machine's queue still serializes every Bazel run.

## Confirmation

The scenarios of "command-runs.run-and-wake", and the share of idle steps (looks and polls) in the report falling against its baseline.

Baseline, over the 110 tasks merged from 2026-12-02 to 2026-12-09: 40% of steps only look or wait (17,586 of 43,479 steps).
