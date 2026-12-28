+++
title = "A delivery answers for the ledger of its commit, whoever recorded each result"
component = "probata-delivery"
supersedes = "validations-carry-over-to-a-continuation"
+++

## Context

The guard of a delivery accepted a ledger entry only when a validator of the delivering task, or of a task it continues, had recorded it in Alondra with the same fingerprint and verdict. To ask that only of the work of the branch, Alondra compared each commit with its base to tell the checks of the branch from those of the base. That comparison failed when the branch implemented a rule its base lacked: the base could not list its checks with the branch's marks, every check counted as of the branch, and two deliveries were asked to validate 1852 and 1864 results other tasks had recorded. The same rule refused ledger files no check explained, which also needed the base to tell what the branch added.

## Decision

Validating a commit asks one question, the same for any branch: does every check hold a valid result in the ledger of that commit? Asking for validation lists what the spec engine finds not valid there, and the delivery needs exactly that to be recorded. A valid result counts whoever recorded it: a validator of this task, another task, a continuation's original, or `alondra spec run` and `alondra spec record` outside any round. Alondra never compares the ledger with the base, and a ledger file no check explains blocks nothing. The rules about which files a branch changed (files no spec covers, files outside the task, files changed after validation) still compare with the base, since that is what they ask.

## Consequences

A branch is never asked to validate results other tasks recorded, and a continuation delivers what its original validated with no rule of its own. A result written by hand in the ledger counts like any other: the ledger is trusted as continuous integration already trusts it. The refusal `ledger_unrecorded` and the comparison of the ledger with the base go away. Tasks stored by earlier versions still read: what they stored about the ledger of the branch is ignored.

## Confirmation

`task-flow.probata-delivery`, scenarios `a-round-lists-its-checks`, `a-result-counts-whoever-recorded-it` and `another-tasks-results-count`; `task-flow.blocked-delivery`, scenarios `a-valid-entry-needs-no-validation`, `round-and-delivery-agree` and `a-stray-ledger-file-blocks-nothing`; `task-flow.continuation`, scenarios `validated-work-is-delivered`, `whole-chain-counts`, `records-of-any-task-count` and `stored-continuation-delivers`.
