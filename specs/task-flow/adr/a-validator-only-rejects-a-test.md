+++
title = "A validator only rejects a test: its pass comes from Probata's ledger"
component = "validation-verdicts"
+++

## Context

A round of a Probata project lists only what the ledger does not hold valid, so a test that passes is never listed. "record_validation" still took a pass from the validator, a second record of a fact the ledger already holds. A rejection of a passing test was stored but changed nothing, because the round did not list that test. And nothing asked anyone whether a new test proves its rule: Probata does not list adequacy.

## Decision

Alondra refuses to record that a test passed. The validator reads the tests the work adds or changes and records only a test that does not prove its rule, as unmet with its reasoning. The task keeps that rejection, and it is the one exception to "a valid result in the ledger is enough": the test is listed and holds the delivery of that task, at any fingerprint, until a validator judges it met with its reasoning or its rule is gone from the commit.

The rejection is not written to the ledger. There the test did pass, and an unmet result would make every other branch and continuous integration fail for a judgment about this work.

## Consequences

A good test costs the validator its reading and no record. A pass written by hand in the ledger still counts, as the ledger is trusted. A rejection holds only the task where it was made. When the work changes tests and leaves no judgment to validate, no round opens and no validator reads them. A round stored by an earlier version that lists passed tests as pending no longer waits for them.

## Confirmation

`task-flow.rejected-test`, all its scenarios.
