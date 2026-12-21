# The merge queue

How an accepted pull request enters the default branch. The specs under `specs/merge-queue/` are
the source of truth; where this page disagrees with one, the spec wins.

## The order pull requests enter in
<!-- section: merge-queue.queue-overview explains: merge-queue.queue, decision:alondra-merges-through-its-own-queue, decision:a-pull-request-is-brought-up-to-date-only-to-merge -->

Once you accept a pull request, Alondra brings it up to date with the default branch before merging it, also when it is only behind and nothing conflicts, so what enters the default branch is the commit its ledger certifies. The only exception is a pull request Alondra cannot bring up to date: one stacked on another or targeting a branch other than the default one, or one whose task worktree is missing, dirty or at another commit, or whose update or push failed. That one is merged at the head the node pushed when nothing conflicts, and goes back to the node when something does. A pull request is brought up to date only then: while it waits for your review it stays as the node pushed it. Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes. Those that do not overlap are merged without waiting for each other; those that overlap enter in the order you accepted them, so the second is brought up to date with the first already in. The order survives a restart. GitHub is asked to merge each pull request only at the head Alondra checked, so a commit pushed in between is never merged unchecked.

## The suites Alondra runs itself
<!-- section: merge-queue.expired-suites-overview explains: merge-queue.expired-suites -->

When bringing a pull request up to date leaves a suite whose current fingerprint no ledger version holds, Alondra runs that suite's own command in the task's worktree without waking the node, once per distinct command and one command at a time. When they pass it commits only their ledger entries, pushes them to the task's branch and merges at that commit. It runs only the suites that expired, never the repository's whole test suite, and never creates a task. A suite that fails goes back to the node with the end of its output; one that runs out of its time limit goes back naming the suite and its limit; one that cannot be started goes back naming the program; an expired judgment goes back to the node to judge it again. If the branch moved while a suite ran, nothing is pushed over it. A restart while a suite runs runs it again.

## What the queue may reach
<!-- section: merge-queue.boundary-overview explains: merge-queue.boundary, boundary:merge-queue -->

The queue runs commands and git only in the task's own worktree, pushes only to that task's branch, and depends on the branch update, the spec engine, the spec reading (how it opens the task's worktree to read its specs), the GitHub reads (how it asks GitHub and reads reviews), the task close (which pull request a GitHub answer is) and the task flow (the specs it reads and the validation items it lists).
