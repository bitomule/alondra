+++
id = "probata-results-count-once-shared"
title = "A Probata result counts for a delivery once origin holds it"
status = "accepted"
date = "2026-12-17"
supersedes = []
superseded_by = ""
+++

## Context

Alondra's own engine commits its ledger in the branch, so a delivered pull request always carries what was validated. Since Probata 0.5.0 the ledger is the git ref "refs/probata/ledger", outside every branch, and the command that writes it pushes it. That push can fail without failing the command: the results then exist only in that clone, and continuous integration and other clones do not see them.

## Decision

Before a final delivery Alondra reads the ledger "origin" holds. A delivery whose results are not there at the fingerprints of the delivered commit is refused with "ledger_not_shared", and one whose ledger cannot be read from "origin" with "ledger_unread". The agent repeats the push with "alondra spec run"; Alondra never pushes the ledger itself. A task that delivers without a remote has nothing to share and is checked against the clone's ledger alone.

## Consequences

A delivery needs GitHub to answer, as it already does to read the pull request's base. A repository that refuses pushes to "refs/probata/*" cannot deliver until the user gives that permission.

## Confirmation

The scenarios "results-not-in-origin" and "origin-cannot-be-read" of "task-flow.probata-delivery", and "says-what-origin-lacks" of "spec-reading.probata-commits".
