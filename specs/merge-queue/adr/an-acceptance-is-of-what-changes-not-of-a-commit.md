+++
title = "An acceptance is of what a pull request changes, not of a commit or a delivery"
component = "merge-queue"
+++

## Context

Sending an accepted pull request back to its node took the user's acceptance away, and so did any new delivery. The merge queue does it often: bringing a pull request up to date with the default branch can leave a judgment to repeat, and only the node can repeat it. On 31 December 2026 four accepted pull requests came back that way and the user accepted each one again. Three of them (#1342, #1346 and #1355) merged at the very commit Alondra had already updated them to, so the second acceptance decided nothing. The card did not say that the pull request had been accepted before.

## Decision

The user decided on 31 December 2026 that a pull request with nothing changed since the acceptance merges with it, whatever sent it back, also after a test that failed and then passed; that a conflict the agent resolved always counts as a change, also in a file a tool writes; and that the card of one that changed shows a sentence of the agent and the facts Alondra computes.

Nothing changed when the new head has the files git gives by merging the accepted head with what the new head holds of the base branch, without a conflict and leaving derived files out. Alondra reads it from git's objects and the domain records the answer with the delivery. What cannot be read counts as changed.

Comparing the text of the two diffs was the alternative. It changes when the base branch edits a line nearby, and tools that make it stable also ignore spaces.

## Consequences

The node still delivers again, because that delivery is what says that its work is done and passes the checks of any delivery. The user does not see that delivery when nothing changed. A flaky test can pass on a second run and let the pull request merge without a card.

A message of the user, a request for changes or another base branch ends the acceptance, so an answer the node owes is never merged unseen.

## Confirmation

`merge-queue.standing-acceptance`, `delivery-card.changed-since-accepted`.
