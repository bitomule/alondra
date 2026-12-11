+++
id = "a-merged-delivery-is-never-left-unseen"
title = "A task whose delivery is merged is done or has a wait the user can see"
status = "accepted"
date = "2026-12-11"
supersedes = []
superseded_by = ""
+++

## Context

A task whose delivered pull request had been merged stayed in review for days with no card in the inbox. After the merge its node, running the work it declared for after the merge, registered a second pull request. Registering a pull request withdrew the user's acceptance of the delivery, so the task went back to review; its delivery card named only the merged pull request, and the inbox hides a delivery whose pull requests are all resolved. The node then opened its own round of validation and stopped without recording it. A task in review never wakes its node, the daemon's start did not look at it, and the invariant counted any delivery card not withdrawn as visible, even one the inbox hides.

## Decision

Once every pull request a delivery names is merged, the task ends or has one concrete wait the user can see. A pull request registered after that merge takes the task back to work, where its node owes that pull request like any other it registered and did not present; once presented, it reaches the user on a delivery card of its own. A task in review always has a delivery card the inbox shows. An agent of a task without stages that opened its own round of validation owes its results like a validator. A task an older version left in review with nothing the inbox shows is set right at the daemon's start and its node is woken once with what it lacks.

## Consequences

No task can rest in review without a card the user sees. Work after a merge that needs a new pull request stays in the same task and reaches the user only once its node presents it. A node woken at start that stops again follows the rules for any stop. The invariant reads what the inbox shows, not whether a card exists.

## Confirmation

`task-flow.merged-delivery` and `task-flow.stall/wake-names-own-missing-validation`.
