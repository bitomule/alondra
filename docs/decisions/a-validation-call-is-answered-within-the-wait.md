+++
id = "a-validation-call-is-answered-within-the-wait"
title = "A validation call is answered within the wait, and sending it again joins it"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

record_validation and ready_for_validation make Alondra read the task's commit and its base with git before they are stored. On a Mac short of memory those reads took 19 to 54 seconds, while a node's MCP server waits 30 seconds. A call it stopped waiting for was still stored afterwards, so the validator could not know whether its judgment counted, and every send read two whole commits again. The reads also ran inside the small pool of workers every node's cards are stored in, so they held back the calls of other nodes.

## Decision

A validation call is handled as a final delivery already is. Alondra answers it within 20 seconds with its outcome or with `validation_pending`; the work goes on when the node stops waiting, and the same call sent again by the same node with the same arguments joins it, whatever command id it carries. The commit is read outside the workers that store commands. Each commit is read once and its reading is kept, for the last 8 commits, because a commit never changes. The fingerprints are still computed by Alondra from git's objects. The MCP server sends a validation call up to three times while its answer is lost or pending.

## Consequences

A validator always hears a sure answer: the outcome, a refusal, or that nothing may be recorded yet and that sending the same call again is safe. A round costs one reading of its commit and one of its base, whatever the number of judgments. Up to 8 readings stay in the daemon's memory. The base branch's tip is still asked of GitHub on every call, so what a round lists keeps matching what a delivery requires.

## Confirmation

`node-calls.validation-calls`, `node-calls.resends` and `task-flow.round-readings`.
