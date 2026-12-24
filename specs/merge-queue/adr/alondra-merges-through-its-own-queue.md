+++
title = "Accepted pull requests enter the default branch through Alondra's own queue, not GitHub's merge queue"
component = "merge-queue"
+++

## Context

A pull request should enter the default branch only at a commit whose every check holds a valid result in the ledger. Bringing a pull request up to date can expire tests and judgments, and a pull request merged while only behind its base entered at a commit nobody validated. GitHub's merge queue merges the commit its continuous integration tested on a temporary `gh-readonly-queue/...` branch, so the continuous integration would have to run every expired test itself, and nobody could judge there what expired. Trunk, Aviator, Mergify and Uber's SubmitQueue instead compute what each pull request touches and merge in parallel those that do not overlap. The user decided on 5 December 2026 that the Alondra daemon runs the tests that expire in the queue, without waking an agent, and that running a repository's whole test suite is not part of Alondra. The first version of this queue kept its results in ledger files of the branch and recorded them in a commit of its own. Probata keeps them in `refs/probata/ledger`, outside every branch, and the user decided on 22 December 2026 that Alondra also runs the expired tests of a Probata project, and on 23 December 2026 that work resting on the earlier spec system is redone on Probata.

## Decision

Alondra merges an accepted pull request of a Probata project through its own queue. Before merging it brings it up to date with the default branch, also when it is only behind. A pull request it cannot bring up to date (stacked on another, targeting a branch other than the default one, or whose task worktree is missing, dirty or at another commit, or whose update or push failed) is merged at the head the node pushed when nothing conflicts and goes back to the node when something does. In the task's worktree, at the new head, it runs what the ledger lacks for that commit, as `alondra spec run` does, for one pull request at a time and with the time limit `specs/probata.toml` gives each runner. Nothing is committed: when nothing is left and `origin` holds the results, it asks GitHub to merge exactly that head. Results that do not reach `origin` are shared again, and after 6 tries the pull request goes back to the node. A test that fails, runs out of time or cannot be run, and an expired judgment or composition, go back to the node. Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes; those that overlap enter in the order the user accepted them, the others without waiting. The components of a changed file are the ones its marks name, else the one of its specs folder, else those whose checks read it; a file nothing places overlaps everything. A project Alondra's own engine still reads is merged as before this queue. Alondra never runs a repository's whole test suite and never creates a task when the default branch is broken.

## Consequences

A pull request Alondra brings up to date enters the default branch only at a commit whose checks all hold, and the node is woken after acceptance only for a failure, a judgment or results that cannot be shared. A pull request it cannot bring up to date enters as before, at the head the node pushed. The daemon now runs build commands; they go through the machine's build queue like any build. A file every check reads, such as `specs/probata.toml`, makes its pull request wait its turn with every other. A project of the earlier engine gets the queue only when it moves to Probata. Merges made on GitHub without Alondra do not go through the queue.

## Confirmation

`merge-queue.queue`, `merge-queue.expired-suites`, `merge-queue.boundary`.
