+++
title = "The judgment of a person is the user's answer to a card, and Alondra writes it to the ledger"
component = "validation-verdicts"
supersedes = "a-person-judgment-is-the-users-answer"
+++

## Context

A Probata method can be judged by "person". Probata records who judged as it is told and does not check it, so an agent could write that a person judged. The user's answer was already the record of the validation in the task, but the agent had to copy it to the ledger with a command: a step it could forget, which left the delivery waiting, and a command that let any agent sign as a person.

## Decision

During the validation the agent asks the user with a card that names the check. Alondra fills in its two options and records the option the user presses as the verdict, at the fingerprint of what the card showed. A verdict an agent sends for such a check is refused. Alondra also writes that verdict to Probata's ledger when the user answers, as judged by a person, and shares it. When it cannot, it tries again when the agent next asks for validation or delivers, on that event and never on a timer. It writes only at the fingerprint of what the card showed. The user decided on 2026-12-26 that Alondra writes it.

## Consequences

No agent copies a person's judgment to the ledger. A change of the rule, its criteria or its evidence asks the user again. Alondra decides on the option pressed, never on the words written with it.

## Confirmation

The scenarios of "task-flow.person-judgment".
