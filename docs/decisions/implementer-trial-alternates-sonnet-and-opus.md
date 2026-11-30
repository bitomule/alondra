+++
id = "implementer-trial-alternates-sonnet-and-opus"
title = "The next 40 tasks with approved specs alternate Sonnet and Opus as implementer"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

The claim to test is that, with approved specs, Sonnet implements as well as Opus at much less cost. On 2026-11-30 every task with approved specs had a Sonnet implementer, so there was nothing to compare with by observing alone. The user decided on 2026-11-30 to alternate the two models on purpose.

## Decision

The next 40 tasks whose plan is approved with specs at level light or full alternate the implementer's model, Sonnet first, then Opus, 20 each, at the same reasoning effort. A task keeps its arm for every implementer it runs. A task whose model the user chose, whose specs are at level none, or whose account does not offer the arm's model stays out and takes no place. The trial ends by itself after 40 tasks.

## Consequences

About 20 tasks cost Opus prices for their implementation. Alternating, rather than picking by size or kind, keeps the two groups alike. Twenty tasks per arm settle the cost difference and show a large difference in quality; a small difference in quality needs far more tasks, which the report states.

## Confirmation

`sdd-record.implementer-trial`, all its scenarios.
