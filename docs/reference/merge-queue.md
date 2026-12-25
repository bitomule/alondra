# The merge queue

How an accepted pull request of a project whose specs Probata reads enters the default branch. The
specs under `specs/merge-queue/` are the source of truth; where this page disagrees with one, the
spec wins.

## The order pull requests enter in
<!-- section: merge-queue.queue-overview explains: merge-queue.queue, decision:alondra-merges-through-its-own-queue, decision:a-pull-request-is-brought-up-to-date-only-to-merge -->

Once you accept a pull request, Alondra brings it up to date with the default branch before merging it, also when it is only behind and nothing conflicts, so what enters the default branch is a commit whose every check holds a valid result. The only exception is a pull request Alondra cannot bring up to date: one stacked on another or targeting a branch other than the default one, or one whose task worktree is missing, dirty or at another commit, or whose update or push failed. That one is merged at the head the node pushed when nothing conflicts, and goes back to the node when something does. A pull request is brought up to date only then: while it waits for your review it stays as the node pushed it. Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes. Those that do not overlap are merged without waiting for each other; those that overlap enter in the order you accepted them, so the second is brought up to date with the first already in. The order survives a restart. GitHub is asked to merge each pull request only at the head Alondra checked, so a commit pushed in between is never merged unchecked.

A changed file belongs to the components its marks name (`implements:` in code, `spec:` in tests), before or after the change. A file without marks belongs to the component of its specs folder, or to those whose checks read it. A file `ignore` names belongs to none, and a file nothing places makes its pull request wait its turn with every other.

A project whose specs Alondra's own engine still reads does not use this queue: its pull requests are merged as before, until it moves to Probata.

## The tests Alondra runs itself
<!-- section: merge-queue.expired-suites-overview explains: merge-queue.expired-suites -->

When bringing a pull request up to date leaves a test without a valid result, Alondra runs it in the task's worktree without waking the node, as `alondra spec run` does: only what the ledger lacks for that commit, never the repository's whole test suite, and the tests of one pull request at a time. The results are kept outside the branches, so nothing is committed: once GitHub holds them, the pull request is merged at that same head. If they do not reach GitHub, Alondra shares them again without running the tests again, and after 6 tries the pull request goes back to the node. A test that fails goes back with what its runner said; one that runs out of the time limit `specs/probata.toml` gives its runner, or that cannot be run, goes back saying so. A judgment or a composition that expired goes back to the node once the tests have run, naming only that. If the branch moved while a test ran, the pull request is not merged and nothing is pushed over it. A restart while a test runs runs it again. Alondra never creates a task for any of this.

## What the queue may reach
<!-- section: merge-queue.boundary-overview explains: merge-queue.boundary, boundary:merge-queue -->

The queue runs commands and git only in the task's own worktree and pushes only to that task's branch; the results go to the ledger, outside every branch. It rests on the branch update, on the spec reading (what a commit still owes), on the spec commands (how tests are run and shared) and on the spec engine (the settings of the project).
