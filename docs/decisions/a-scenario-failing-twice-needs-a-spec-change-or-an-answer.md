+++
id = "a-scenario-failing-twice-needs-a-spec-change-or-an-answer"
title = "A scenario that failed in two rounds goes back only after a change of specs or an answer"
status = "accepted"
date = "2026-12-05"
supersedes = []
superseded_by = ""
+++

## Context

In the week before 2026-12-05, 12 scenarios were found unmet in two or more rounds of the same task, across 6 tasks. In one of them the scenario asked the test to start the daemon binary, which two rules of the repository forbid (test layers and the ceiling of programs a test starts); the implementer tried a different way each round instead of asking.

## Decision

When the same scenario (adequate or judged) is unmet in two failed rounds of a task, "ready_for_validation" is refused with "repeated_failure" until, after the later of those rounds, the implementer asked for a change of specs that the user decided, approved or not, or asked the user a question the user answered. The packet of every implementer whose work came back says so, and says to ask whenever a scenario clashes with a rule of the repository.

## Consequences

A third blind attempt is no longer possible; the price is one question or one change of specs. Suites do not count here: they are held back before any round.

## Confirmation

The scenarios of "task-flow.repeated-failure" and "stage-handover.repeated-failure", and the weekly figure "Scenarios that failed twice".
