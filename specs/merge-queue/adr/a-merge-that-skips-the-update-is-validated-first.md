+++
title = "A pull request is merged without being brought up to date only when that merge leaves nothing to validate"
component = "merge-queue"
supersedes = "an-accepted-pull-request-is-updated-only-when-specs-clash"
+++

## Context

Since 30 December 2026 an accepted pull request of a Probata project enters the default branch without being brought up to date when its specs do not clash with what the default branch gained. That same day two pull requests that did not clash left the default branch with two compositions nobody had judged, and the checks of every open pull request failed until someone judged them. One had changed `antigravity-usage`, the other `antigravity-keys`. Neither changed `antigravity`, whose compositions rest on both, and comparing what the two changed never looks at a third component.

Repeating that merge with the results of that moment, each side had nothing left to validate and the two together left exactly those two compositions. Reading it takes about 7 seconds and needs no checkout. Over the 90 merges before it, comparing each with the one before, about 1 pull request in 100 would be brought up to date for this reason alone, and 34 already are because they clash.

## Decision

Comparing components stays as the first question, because it is cheap and gives the order in which accepted pull requests enter. When it finds no clash, Alondra makes the merge in git's objects, asks Probata what that tree leaves to validate, and merges the pull request at its head only when the answer is nothing. Whatever is left, a test, a judgment or a composition, brings the pull request up to date, and so does an answer that cannot be read. Nothing runs to give that answer.

The rest of the earlier decision stands. Two changes clash when both change files of one component, or when one changes a component with a judgment that rests on a component the other changes. A file no mark, specs folder or check places clashes with nothing, and a file that says how every check runs clashes with everything. What is compared is what the pull request changes and what the default branch gained since the commit both hold. A pull request that conflicts, that carries what already merged, or whose head is not known to have nothing left to validate is brought up to date.

When one has to be brought up to date, what keeps Alondra from doing it never lets it through: it is tried again on events and never by a timer, and after 6 failed tries it goes back to the node with the reason. A worktree with uncommitted changes, or at a commit the pull request does not hold, sends it back at once. A conflict sends it back, also one that only appears when its commits are replayed. Tests run in the worktree at the new head, for one pull request at a time, with the time limit of their runner, and the merge waits until `origin` holds the results. One into a branch other than the default one, and one of a project whose specs Probata does not read, are merged at the head the node pushed. Alondra never creates a task when the default branch is broken.

Teaching the comparison about components that rest on both sides was the alternative. It would repeat by hand what Probata's fingerprints already know, and miss the next thing a fingerprint reads.

## Consequences

A merge through the queue never leaves the default branch with something to validate that both sides had valid. When the default branch already lacks a result, the next accepted pull request is brought up to date and goes back to its node to give it, because its own checks would fail too.

The default branch can still hold a tree nobody tested whole: a test whose component neither side changed keeps its result although code it uses did change. Two pull requests that do not clash can still break each other that way, and the tests that run on the default branch after a merge find it then. A rule without marks on its code, or a file marked for the wrong component, hides a clash.

Each merge that skips the update costs one reading of the merged tree for each head of the pull request and of the default branch.

## Confirmation

`merge-queue.queue`, `merge-queue.expired-suites`, `merge-queue.boundary`.
