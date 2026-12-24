+++
title = "Work reaches a validator only with its suites passed on its commit"
component = "spec-engine"
+++

## Context

In the week before 2026-12-05, 84 tasks went through validation and validators sent back 68 rounds; 19 of those rounds had a suite failing, something the implementer could have seen alone. Each round is a new agent that runs every suite again. The implementer could not even make the whole repository's suite pass before validation, because the repository's check of its own specs failed on judgments that only the validator records.

## Decision

Alondra opens a round of validation only when every suite the spec engine reports on the commit holds a pass at its current fingerprint, which only a passing "alondra spec run" writes. Otherwise "ready_for_validation" is refused with "suites_not_passed", naming each suite and its command. Alondra reads the commit and never runs a suite. The repository's check of its own specs no longer fails on judgments not recorded yet; it still fails on suites without a pass, on judgments recorded unmet, and on a ledger that does not load.

## Consequences

The implementer pays for the mechanical checks before a validator starts. A suite whose pass holds at its fingerprint is valid and is not listed for the validator again (decision "task-flow/a-delivery-answers-for-the-ledger-of-its-commit"), so an entry written by hand without a passing run counts like any other. Judgments missing on main are no longer caught by "bazelisk test //..."; the delivery gate and "alondra spec validate" in the pull request check still refuse them.

## Confirmation

The scenarios of "task-flow.suites-before-validation" and "spec-engine.repository-check", and the weekly figure "Sent back with a failing suite" falling from 19 of 68 rounds.
