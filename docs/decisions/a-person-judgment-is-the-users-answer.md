+++
id = "a-person-judgment-is-the-users-answer"
title = "The judgment of a person is the user's answer to a card, never an agent's word"
status = "accepted"
date = "2026-12-17"
supersedes = []
superseded_by = ""
+++

## Context

A Probata method can be judged by "person". Probata records who judged as it is told and does not check it, so an agent could write that a person judged. Alondra's own engine has no such rule.

## Decision

During the validation the agent asks the user with a card that names the check. Alondra fills in its two options and records the option the user presses as the verdict, at the fingerprint of what the card showed. A verdict an agent sends for such a check is refused. The delivery counts the entry of the ledger only when it matches that record.

## Consequences

The delivery of a task with such rules waits until the user answers. A change of the rule, its criteria or its evidence asks the user again. Alondra decides on the option pressed, never on the words written with it.

## Confirmation

The scenarios of "task-flow.person-judgment".
