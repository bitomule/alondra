+++
id = "a-spec-decision-is-a-wait-for-the-user"
title = "A decision on the specs the user has still to make is a wait for the user, and no other card records it"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

A change of a task's specs, or a decision proposed for them, goes to the user on a card of Alondra's own. When the agent ended its turn waiting for that card, Alondra counted the turn as empty: it woke the agent up to three times with a reminder it could not follow, and then opened a case for the orchestrator. To stop the reminders, the orchestrator told the agent to ask the user a question only to record the wait, and raised a problem that offered to close the task. One change of specs filled the user's inbox with three cards.

## Decision

A card on a task's specs that the user has not answered is a wait for the user, like a question of the task's agent or its plan: the task reads as waiting for the user, the agent is not woken and no case is opened. While it is open, a blocking question or request of the agent to the user and a problem the orchestrator raises about the task are refused when they are sent. Nothing is withdrawn afterwards to clean up. A question about something else still reaches the user when it does not block. The wait ends on events only: the user's answer, which the agent is told, or the card withdrawn unanswered, which counts as any other wait that lapses.

## Consequences

A change of specs produces one card in the user's inbox. An agent that needs to ask something else while it waits asks without blocking. The orchestrator gets no case for such a task and cannot raise a problem about it until the user decides. Cards already open from before this change are left as they are.

## Confirmation

`task-flow.spec-decision-wait`.
