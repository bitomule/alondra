+++
id = "same-command-runs-once"
title = "A command several suites share runs once per round, and only when it is exactly the same"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

The same test target is declared as the suite of many components: on 2026-12-08 Alondra's specs had 92 suites and 39 distinct commands, and one target sat in 12 suites. A round of validation ran each suite's command apart, so one target ran up to 12 times on the same commit. Joining different command lines into one by their text was tried and removed: it is not a sound way to batch suites, and a project declaring how to join them is not wanted either.

## Decision

When "alondra spec run" runs the suites not validated, suites whose commands are exactly the same list of arguments share one run, with the longest time limit among them, and each suite takes that run's verdict and writes its own ledger entry at its own fingerprint. Commands that differ in any argument run apart. Nothing joins, splits or rewrites a command. Lint reports suites with the same command, so a project can give each target one suite.

## Consequences

A round runs each distinct command once. A suite's verdict still says that its own command ended well, as the suite-level pass already did. Suites that run overlapping but different commands still repeat work; giving each target one suite is the project's reorganization, guided by the lint.

## Confirmation

`spec-cli.run-pending/same-command-runs-once`, `spec-cli.run-pending/shared-command-failure-printed-once`, `spec-cli.run-pending/shared-command-takes-the-longest-limit` and `spec-engine.lint/same-command`.
