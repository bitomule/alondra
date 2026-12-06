+++
id = "project-format-sets-the-ledger-format"
title = "The ledger is written in the format the project's alondra.toml declares"
status = "accepted"
date = "2026-12-05"
supersedes = []
superseded_by = ""
+++

## Context

The ledger has no field that says its format. Release 0.3.83 brought format 2 (several fingerprints per entry) and its "alondra spec" wrote format 2 everywhere. A branch made before that change reads only format 1, so once the installed alondra recorded an entry there, the branch's own tests could no longer load its specs and the whole repository's suite failed for a reason the branch did not cause.

## Decision

The "format" of "alondra.toml" also sets the ledger format: "format = 1" writes format 1 and "format = 2" writes format 2. The engine reads both whatever is declared. A project moves to the next format by changing that number in a commit of its own, and an older engine refuses a newer number with "unsupported_format" instead of misreading it. This narrows the last sentence of "ledger-entries-keep-recent-fingerprints": the next recording writes the format the project declares.

## Consequences

Installing a newer alondra never changes the format a branch reads. Until a project declares "format = 2", its entries keep one fingerprint and two branches that recorded the same entry conflict as before format 2. The move of this repository to "format = 2" waits until a release whose alondra reads it is installed.

## Confirmation

The scenarios of "spec-engine.ledger-format" and "spec-cli.declared-format", where the reader of format 1, kept as it was before format 2, reads what a project of format 1 gets.
