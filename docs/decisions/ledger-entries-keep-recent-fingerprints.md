+++
id = "ledger-entries-keep-recent-fingerprints"
title = "A ledger entry keeps its last 8 validated fingerprints, and two versions join"
status = "accepted"
date = "2026-12-05"
supersedes = []
superseded_by = ""
+++

## Context

An entry held one fingerprint, overwritten on every validation. Two branches that validated the same suite at different states wrote the same line, and every merge stopped there and had to be resolved by hand. The entry of a suite of the component that owns the rest of the repository changes on nearly every pull request, so this happened several times a day.

## Decision

An entry keeps the fingerprints it was validated at, newest first, at most 8 per kind; a ninth drops the oldest. A scenario or reference entry keeps one record per fingerprint, each with its own verdict and evidence. An entry is valid when it holds the current fingerprint, and the verdict that counts is the one recorded at that fingerprint.

Two versions of an entry join by taking the newest of each side in turn, ours first, keeping 8 and never repeating a fingerprint. When both sides recorded the same fingerprint with different verdicts, "unmet" wins. A git merge driver, `alondra spec merge-ledger`, applies this join to `specs/ledger/**`; it is declared in `.gitattributes` and registered once per clone.

Entries written with one fingerprint as a string still read, as an entry holding that one fingerprint; the next recording writes the new form.

## Consequences

git no longer stops on a ledger entry in a local merge. A merge done by the code host does not run the driver, so whoever brings a branch up to date applies the same join. Joining keeps what each branch validated but certifies nothing new: an entry whose merged fingerprint neither side validated is stale, and has to be validated again. Entries grow up to 8 times their old size, well under the 65536 byte limit of a ledger file.

## Confirmation

`spec-engine.ledger`, `spec-engine.ledger-merge`, `spec-cli.merge-driver`.
