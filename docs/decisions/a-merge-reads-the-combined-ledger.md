+++
id = "a-merge-reads-the-combined-ledger"
title = "Before merging a pull request whose base moved, Alondra reads its combination with the base"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

CI validates a pull request combined with its base as the base was when CI ran, and Alondra brings a branch up to date only when GitHub reports a conflict. A pull request accepted while its base moves on without a conflict is merged as it is, so the base receives a combination nobody read with the spec engine. With ledger entries kept one file per subject, an entry can only expire in a combination when both sides changed its inputs. Both sides then recorded it, git reports a conflict, and the existing update path reads the result. What breaks without a conflict are the rules that cross files: a spec citing a decision the other side deleted, a test marking a scenario the other side renamed, two files claiming one spec identifier. Bringing every pull request whose base moved up to date before merging would close that too, but each one would push a new head and wait for CI again, and with several pull requests accepted at once every merge would delay the others. The user decided on 9 December to read the combination without touching the branch.

## Decision

Before Alondra merges an accepted pull request of a repository with specs, which targets the default branch, is not stacked on another and whose head does not contain the tip of its base, it fetches the base into the task's own worktree, builds the combination of the head with that tip in git's objects without moving any reference or file, and reads it with the spec engine. It reads each pair of head and tip once while the daemon runs. When the combination lists nothing beyond what the base's tip already lists, the pull request is merged at the head the node pushed. When it lists more, or the specs do not load there, Alondra brings the branch up to date following the user's setting to update a branch with its base and gives the pull request back to the node with only what the combination added. A failed fetch leaves the pull request unmerged until the next look. A conflict goes the way it went before.

## Consequences

A merge Alondra performs no longer leaves the default branch with a combination the spec engine refuses, outside the seconds between the last reading and GitHub's merge, which stay out of scope. A pull request whose combination reads as validated is merged without a push, a new CI run or a message, at the cost of one fetch and one reading of the specs. A pull request is never held back by what the base already owes. A repository without specs, a stacked pull request and one that targets another branch keep the merge they had. Pushes made outside Alondra, or with an administrator's bypass, are not covered; the protection of the default branch is the guard for those.

## Confirmation

`branch-update.combined-read`.
