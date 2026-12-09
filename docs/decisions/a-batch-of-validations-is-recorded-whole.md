+++
id = "a-batch-of-validations-is-recorded-whole"
title = "A list of validation results is recorded whole or not at all"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

On 2026-12-08, between 08:00 and 13:15, nodes made 441 calls to record_validation and the spec command, one per scenario, and each call re-read a context of 100 to 300 thousand tokens. In the validation sessions they were most of the turns: 102 of 162, 103 of 136 and 81 of 210.

## Decision

record_validation takes a list of 1 to 100 results. The list is checked whole before anything is stored: when any item is wrong, nothing is recorded and the refusal names every wrong item by its position, subject and field. The commit is read once for the whole list. The single form stays. The user decided on 2026-12-08 that a list with one wrong item is refused whole.

## Consequences

A validator spends one turn per spec or suite instead of one per scenario. A validator that sends a wrong list fixes every item the refusal names and sends the list again; it never has to find out which items were stored.

## Confirmation

The scenarios of "node-calls.validation-batch", and the figure "Turns per validation round" of "metrics-report.token-spend" against its baseline.

Baseline, over the 110 tasks merged from 2026-12-02 to 2026-12-09: 53 turns per validation round (4676 turns of validators' sessions over the 88 rounds of the 12 tasks a validator ran for).
