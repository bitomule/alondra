+++
id = "derived-files-take-the-base-version"
title = "Derived files take the base's version when Alondra brings a branch up to date"
status = "accepted"
date = "2026-12-02"
supersedes = []
superseded_by = ""
+++

## Context

A ledger is a record derived from the rest of the repository: each entry holds the fingerprint of the inputs it checked, so an entry that no longer holds is found again by reading it. When a change that rewrites many ledger entries reaches the base, every open branch that also wrote ledger entries conflicts with it, and each node spent turns bringing the base in, asking for permission to run `git checkout --ours` or `--theirs`, resolving entries by hand and validating again. A git merge driver declared in `.gitattributes` was considered and rejected as the whole answer: git never runs a driver when one side deletes a file the other changed, a driver cannot tell which side is the base (the current side is the base in a rebase and the branch in a merge), and GitHub keeps reporting the pull request as conflicting, so the node would be woken anyway.

## Decision

Alondra brings a task's branch up to date with its base itself when every conflicting file is derived. Derived files are the project's spec ledger and every path the base's `.gitattributes` marks with the attribute `alondra-derived`; only the base's declaration counts. Each derived file in conflict takes the base's version, or is deleted when the base deleted it. The update follows the user's setting to update a branch with its base (rebase by default, or merge), is built without touching the worktree, is pushed with a lease on the head Alondra read, and only then moves the clean worktree to the new head. Any other conflicting file, a worktree with uncommitted changes or at another commit, or a branch that moved on the remote leaves everything as it was and the conflict goes to the node as before.

## Consequences

A conflict made only of ledger entries costs no manual resolution and no permission. Entries the task had recorded and the base also changed are replaced by the base's; those that no longer hold on the new head are listed again by the spec engine, and nothing else is. A repository declares other derived records, such as another tool's ledger, with one line of `.gitattributes`, and a task branch cannot widen that list for itself.

## Confirmation

`branch-update.derived-files`, `branch-update.presented-pr`, `task-flow.changes-from-the-base`.
