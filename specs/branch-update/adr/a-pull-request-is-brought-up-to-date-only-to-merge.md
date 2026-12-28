+++
title = "Alondra brings a pull request up to date with its base only to merge it"
component = "branch-update"
+++

## Context

Alondra brought a pull request up to date with its base in three moments: when a node presented it and it conflicted only in derived files, while it waited for the user's review, and before merging it. Each update could expire suites, and the node had to validate them again. One pull request went through that three times in a row: 20 to 360 checks reopened each time, one to one and a half hours per round, and the base moved again before the round ended. Replaying the branch also changed the hashes of the commits its plan cited as evidence, so the final result was refused.

## Decision

The user decided on 11 December 2026 that Alondra brings a pull request up to date with its base only when it is about to merge it, after the user accepted it. A presented pull request, and one waiting for the user's review, stays at the head the node pushed, even when it is behind its base or conflicts with it only in derived files. A conflict in any other file is still refused at presentation. So is any conflict that merging would not resolve, because Alondra does not bring that pull request up to date: one stacked on another still open, or one that targets a branch other than the default and carries nothing that merged into it. A commit cited as evidence counts when the branch holds it or a commit with the same change.

## Consequences

A pull request is brought up to date once, and the node never chases its base. On GitHub a pull request under review may show a conflict in the ledger until the merge queue resolves it. The `pr_branch_updated` refusal is no longer given at presentation. The user reviews the pull request as the node validated it, not the merged tree; the merge queue validates the merged tree before it enters the base.

## Confirmation

`branch-update.presented-pr`, `branch-update.delivered-pr`, `merge-queue.queue`, `task-close.rebased-evidence`.
