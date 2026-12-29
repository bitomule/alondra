+++
title = "A card a task's node writes belongs to the task"
component = "task-ownership"
+++

## Context

A node's card was its session's: only the session that wrote it listed it among its open cards,
withdrew it or replaced it. The delivery gate counted every unanswered card of the task, whoever
wrote it. When a task went on in a new session, the new session could neither see nor withdraw a
card the earlier one left open, yet that card refused its final result, and the orchestrator could
not withdraw it either. Only the user answering it by hand let the task deliver.

## Decision

A card a node writes on its task belongs to the task. Its author, or the node that holds the task
now, acts on it: lists it, withdraws it, replaces it, and is held to the rules it puts on its
author (one blocking question at a time, a clarification settled first), and a clarification the
user asks of it reaches the node that holds the task now, as an answer already does. Nothing
changes between tasks: a node of another task never acts on it, a node never withdraws a card the
orchestrator or Alondra wrote, and the orchestrator never withdraws a node's card.

The delivery gate keeps counting every unanswered card of the task. Since the node that delivers
holds the task, it can always clear what holds its delivery back, so no card is left that nobody can
act on, and neither the orchestrator nor the gate needs an exception for an author that is gone.

## Consequences

A new session reads the earlier session's open cards and withdraws or replaces them as its own.
A task keeps one blocking question at a time across its sessions. The orchestrator gains no power
over the cards a node puts in front of the user: when one must go, it tells the task's node.

## Confirmation

`task-flow.card-owner`.
