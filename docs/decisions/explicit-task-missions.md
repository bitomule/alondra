+++
id = "explicit-task-missions"
title = "New tasks describe their coherent work and verification"
status = "accepted"
date = "2026-12-05"
supersedes = []
superseded_by = ""
+++

## Context

Each task starts a node, a worktree and separate validation. A title alone does not provide an
explicit mission, and creating one task per finding repeats that cost and the surrounding context.

## Decision

A new task needs a mission with at least two non-empty lines describing its coherent work and
verification. The daemon checks that structure for direct creation and suggestions that become
tasks. Independent reviewers, continuations and approved plan phases use the same structure.
Related work stays in an existing task where it fits; the orchestrator judges that coherence.

## Consequences

The orchestrator receives a clear refusal for absent, blank and one-line missions. The daemon
does not infer semantic quality or overlapping file ownership from prose. Existing saved launch
plans remain usable for validation and reopening, and no stored format or task lifecycle changes.

## Confirmation

`node-calls.task-missions` covers mission structure, suggestions and existing launch plans.
