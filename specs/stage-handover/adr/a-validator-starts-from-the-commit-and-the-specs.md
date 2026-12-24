+++
title = "A validator starts from the delivered commit and the approved specs only"
component = "stage-handover"
+++

## Context

A validator started from the same packet as any other role: it named the approved plan and the task's record, listed every change of the specs with what the implementer and the user said, and repeated beside each check what an earlier validator said of it. On 2026-12-24 a round of 1,639 checks had been ended with 1,633 of them not run. The explanation of that validator, about 2,160 characters, was repeated beside each one, the packet needed about 1,224,382 tokens, and no validator of the task could start.

## Decision

A validator receives nothing of the implementer's conversation, neither the public record nor the last turns. It receives the worktree at the delivered commit and the approved specs, and judges from there. Alondra adds only its own instructions: what a validator does, and the checks to validate, by name and without what anyone said of them, up to 100 and the rest by count. This holds in every round and every time a validator's session starts again, and the tool that reads the task's conversation is refused to it. For the validator this replaces what "a stage handover is a short packet that references the plan, the task's record and the specs" says of the plan and the record.

## Consequences

The judgment is independent, and what a validator starts from does not grow with the rounds or with the task. A validator does not see why an earlier one stopped, so it may find the same obstacle again. It learns the points of the plan it has to prove when it delivers, from the answer of the delivery itself. A validator whose session starts again in the middle of a round goes on from what it recorded.

## Confirmation

`stage-handover.validator`.
