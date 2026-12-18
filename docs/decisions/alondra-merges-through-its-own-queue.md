+++
id = "alondra-merges-through-its-own-queue"
title = "Accepted pull requests enter the default branch through Alondra's own queue, not GitHub's merge queue"
status = "accepted"
date = "2026-12-11"
supersedes = []
superseded_by = ""
+++

## Context

The spec ledger lives in the branch and certifies its commit: a pull request may enter the default branch only at a commit whose ledger holds the current fingerprint of every suite and judgment. Bringing a pull request up to date can expire suites, and a pull request merged while only behind its base entered at a commit nobody validated. GitHub's merge queue merges exactly the commit its continuous integration tested, built on a temporary `gh-readonly-queue/...` branch where nobody can add a commit, so the ledger entry of that commit could never be recorded there: the continuous integration would have to run the tests itself. Trunk, Aviator, Mergify and Uber's SubmitQueue instead compute what each pull request touches and merge in parallel those that do not overlap. The user decided on 5 December 2026 that the Alondra daemon runs the suites that expire in the queue, without waking an agent, and that running a repository's whole test suite is not part of Alondra.

## Decision

Alondra merges an accepted pull request through its own queue. Before merging it brings it up to date with the default branch, joining the ledger, also when it is only behind. A pull request it cannot bring up to date (stacked on another, targeting a branch other than the default one, or whose task worktree is missing, dirty or at another commit, or whose update or push failed) is merged at the head the node pushed when nothing conflicts and goes back to the node when something does. It runs the command of each suite that expired, once per distinct command and one command at a time, in the task's worktree; when all pass it commits only their ledger entries, pushes them to the task's branch and asks GitHub to merge exactly that head. A failed or timed-out suite, or an expired judgment, goes back to the node. Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes; those that overlap enter in the order the user accepted them, the others without waiting. Alondra never runs a repository's whole test suite and never creates a task when the default branch is broken.

## Consequences

A pull request Alondra brings up to date enters the default branch only at a commit its ledger certifies, and the node is woken after acceptance only for a failure or a judgment. A pull request it cannot bring up to date enters as before, at the head the node pushed. The daemon now runs build commands; they go through the machine's build queue like any build. A component that depends on every other, such as a rest owner with a whole-repository suite, makes every pull request overlap and puts a long suite in the queue; splitting it into components generated from the build graph removes that. Merges made on GitHub without Alondra do not go through the queue.

## Confirmation

`merge-queue.queue`, `merge-queue.expired-suites`, `merge-queue.boundary`.
