+++
title = "An accepted pull request is brought up to date only when its specs clash with what the default branch gained"
component = "merge-queue"
supersedes = "an-accepted-pull-request-merges-only-up-to-date"
+++

## Context

Since 29 December 2026 an accepted pull request of a Probata project entered the default branch only at a commit that held its latest head. Every merge made the others behind, and each was brought up to date and tested again, one at a time on the whole machine. On 30 December runs of 45 to 84 minutes ended without a merge, cut by a time limit, and no pull request went back because a test failed.

Asking the build tool which tests a change reaches does not help to skip the update: almost every test depends on common crates. Over the merges since 20 December, that answer would let 1 or 2 pull requests in 100 enter as they are. Over the 84 merges since 27 December, comparing components would let 67 in 100 enter when the default branch gained one pull request, 50 when it gained two and 24 when it gained six. Other merge queues that skip the update do the same: they compare the declared parts of the pull request with those of what landed since, and merge at once when none is shared.

## Decision

The user decided on 30 December 2026 that, in a project with specs, an accepted pull request enters without being brought up to date when its specs do not clash with what the default branch gained; that when they clash every test is run on the updated branch, and the build tool skips those nothing changed for; and that a pull request waits for another only when they share a part.

Two changes clash when both change files of one component, or when one changes a component with a judgment that rests on a component the other changes. The same rule decides whether a pull request is brought up to date and whether it waits for one accepted before it. A file no mark, specs folder or check places clashes with nothing: about 7 in 10 pull requests change one, so counting it as a clash would bring almost every one up to date again. A file that says how every check runs clashes with everything. What cannot be read clashes too.

What is compared is what the pull request changes and what the default branch gained since the commit both hold. A pull request brought up to date is therefore not brought up again for a commit that does not clash with it. A pull request that conflicts, that carries what already merged, or whose head is not known to have nothing left to validate is brought up to date as before.

When one has to be brought up to date, nothing of the earlier decision changes. What keeps Alondra from doing it never lets it through: it is tried again on events and never by a timer, and after 6 failed tries it goes back to the node with the reason. A worktree with uncommitted changes, or at a commit the pull request does not hold, sends it back at once. A conflict sends it back, also one that only appears when its commits are replayed. Tests run in the worktree at the new head, for one pull request at a time, with the time limit of their runner, and the merge waits until `origin` holds the results. One into a branch other than the default one, and one of a project whose specs Probata does not read, are merged at the head the node pushed. Alondra never creates a task when the default branch is broken.

## Consequences

The default branch can hold a tree nobody tested whole. Two pull requests that do not clash can still break each other, for example when one changes a function the other starts to use from another component, or when both change a file without marks. The Rust tests that run on the default branch after a merge find it then, not before, unless another merge cancels them; those of the apps do not run there. The next pull request that is brought up to date finds it too. A rule without marks on its code, or a file marked for the wrong component, hides a clash.

A pull request the user accepted later can enter before one whose tests are running. A worktree is made again only for a pull request that has to be brought up to date. Until Alondra uses the version of Probata that proves a commit with one complete run, a clash runs what the ledger lacks, as today.

## Confirmation

`merge-queue.queue`, `merge-queue.expired-suites`, `merge-queue.boundary`.
