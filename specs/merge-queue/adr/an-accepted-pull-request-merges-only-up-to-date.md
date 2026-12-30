+++
title = "An accepted pull request of a Probata project enters the default branch only up to date, or goes back to its node"
component = "merge-queue"
supersedes = "alondra-merges-through-its-own-queue"
+++

## Context

A pull request should enter the default branch only at a commit whose every check holds a valid result in the ledger. Alondra has its own queue for that instead of GitHub's merge queue, which would make the continuous integration run every expired test and leaves nobody to judge what expired. The first decision on this queue let a pull request that Alondra could not bring up to date be merged at the head the node pushed when nothing conflicted, and counted a released worktree among those cases. Alondra releases the worktree of a task that waits for the user's review, so that exception became the usual case: on 27 and 28 December 2026, 30 pull requests entered the default branch with a tree nobody had tested, and the log did not say so. On 26 December two pull requests validated apart left the default branch without compiling for more than two hours. On 29 December 2026 the user decided what happens when a pull request cannot be brought up to date: it is tried again, on events and never by a timer, and then goes back to the node, and it goes back at once when its worktree holds work the pull request does not have.

## Decision

Alondra merges an accepted pull request of a Probata project through its own queue, and only at a commit that holds the head of the default branch it read right before. One that is behind is brought up to date in the worktree that has its branch, made again when Alondra released it. One that already holds the default branch, and that the delivery left with nothing to validate, is merged at its head without making its worktree again.

What keeps Alondra from bringing it up to date never lets it through:

- A worktree that cannot be made again, a default branch that cannot be read, an update that cannot be built in time or a push the remote refuses is tried again only when something happens that can change the answer: the default branch gains a commit, the checks of the pull request end, GitHub answers again after a request it did not answer, the daemon starts or the user presses Retry. Time passing never starts a try, as the user decided. The task shows why it waits and offers Retry, and after 6 failed tries the pull request goes back to the node with the reason. A push to its branch is no new try: it takes the user's acceptance away.
- A worktree with uncommitted changes, or at a commit the pull request does not hold, sends it back at once and stays as it is. A clean worktree at an earlier commit of the pull request, or at the one Alondra itself replaced, holds nothing of its own, so it is moved to the head.
- A conflict sends it back, also one GitHub does not report and only appears when its commits are replayed.

In that worktree, at the new head, Alondra runs what the ledger lacks for that commit, as `alondra spec run` does, for one pull request at a time and with the time limit `specs/probata.toml` gives each runner. Nothing is committed: when nothing is left and `origin` holds the results, it asks GitHub to merge exactly that head. Results that do not reach `origin` are shared again, and after 6 tries the pull request goes back to the node. A test that fails, runs out of time or cannot be run, and an expired judgment or composition, go back to the node.

Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes; those that overlap enter in the order the user accepted them, the others without waiting. The components of a changed file are the ones its marks name, else the one of its specs folder, else those whose checks read it; a file nothing places overlaps everything. They are read in the worktree, so when several accepted pull requests of a repository wait, a released one is made again to tell whether they overlap.

Two kinds are still merged at the head the node pushed, and the log says why: one that targets a branch other than the default one and carries nothing that merged into it, and one of a project whose specs Probata does not read. One stacked on another waits for the one below to merge and is then replayed onto the default branch. Alondra never runs a repository's whole test suite and never creates a task when the default branch is broken.

## Consequences

A pull request whose first try failed can wait for a long time in a quiet repository; the task says so and the user can press Retry. A merge takes longer: making the worktree again and running what expired come before it, for one pull request at a time. More pull requests go back to the node after the user accepted them, and the user accepts them again. A commit that reaches the default branch outside Alondra in the seconds between the last look and the merge can still go untested. A file every check reads, such as `specs/probata.toml`, makes its pull request wait its turn with every other. Merges made on GitHub without Alondra do not go through the queue.

## Confirmation

`merge-queue.queue`, `merge-queue.expired-suites`, `merge-queue.boundary`.
