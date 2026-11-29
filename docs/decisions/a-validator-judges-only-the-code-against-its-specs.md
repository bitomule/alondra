+++
id = "a-validator-judges-only-the-code-against-its-specs"
title = "A validator judges only the code against its specs and hands back what blocks a delivery"
status = "accepted"
date = "2026-11-28"
supersedes = []
superseded_by = ""
+++

## Context

In a task in stages the validator judges the implementer's work against its specs and never changes code. A validator that met every validation of its round could still be unable to deliver: its pull request conflicted with the base branch, or the repository's own checks were not clean on the commit it received. end_validation was refused because nothing failed, the delivery was refused because of the conflict, and a rebase by the validator would have been refused as code it did not receive. The only way out was to cancel the task and continue it in a new one.

## Decision

A validation is about the code against its specs, never about a pull request, a hosting service or the repository's other checks. When every validation of its round is met and something outside the specs blocks the delivery, the validator ends the round with end_validation and says in its findings what blocks it. Alondra accepts that end on the states of the round's validations alone, never on the words of the findings. The round ends as blocked, not failed, and does not count toward the limit of failed rounds. An implementer takes the work with the findings; the validator never rebases or resolves conflicts. What the validator recorded keeps counting at the same fingerprints, so after the update only what the spec engine lists again goes to a new validator, and when it lists nothing the implementer delivers. In a task without stages the same agent is told to fix it and goes on.

## Consequences

A task in stages always has a way out of a validated round that cannot be delivered, and stays in the same task, with its approved specs and its records. A validator could hand back work it could have delivered; the cost is one more stage, and the work is not judged again unless the spec engine lists it. Rounds stored before this change read as they were; a blocked round is a new state of a round, and its handover a new cause.

## Confirmation

`task-flow.blocked-delivery`, all its scenarios, and `stage-handover.packet/blocked-findings-whole`.
