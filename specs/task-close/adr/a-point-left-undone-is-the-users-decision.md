+++
title = "A point left undone when a merged task closes is the user's decision"
component = "task-close"
+++

## Context

A plan may hold a point for after its merge, such as repeating a measurement two weeks later. Once the user had accepted the delivery and it was merged, the task had no honest way to close with that point undone. Its cleanup was refused for lack of evidence, a revised plan was refused because the task was closing, and a result without the point was refused too. One task closed by marking the point with a note that said it was not done, and Alondra showed it as completed.

## Decision

The agent names each point it will not do, with its reason, when it says its cleanup is done. The user always gets one card and chooses to close without doing them or to go on, also when the point is already scheduled elsewhere: Alondra can tell that a schedule exists, not that it does the same work. A point left undone is recorded apart from the evidence and is never shown as completed.

A revised plan after the acceptance is still not reviewed. It would ask the user to read the whole plan again and present the result a second time, and an agent that validates may not present plans.

## Consequences

Every agent has the same way out, whatever its role. The user gets one more card in these cases, sometimes after having asked to schedule the point. A task that is reopened owes the point again.

## Confirmation

`task-close.undone-points`.
