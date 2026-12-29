+++
title = "An agent says what it decided without asking, or that it decided nothing"
component = "delivery-card"
+++

## Context

A delivery told what changed and how it was validated, but not what its agent settled by itself or where it left the approved plan. The user could only find out by reading the change. While summaries were voluntary, none of 69 stored results had a diagram and 14 had a table, so a field an agent may leave out is mostly left out, and the user could not tell "nothing decided" from "forgotten".

## Decision

Whoever built the work declares it when it hands it over: the agent of a task without stages in its final result, and the implementer of a task in stages when it asks for validation. The list is required and may be empty. Alondra keeps it with the round and puts it on the card of the delivery, under a line that says the agent said it. It checks the shape and the limits, never the words. The validator is never given the list, so its judgment stays independent. Returned work carries the previous list to the next implementer, whose own list replaces it.

## Consequences

An agent that forgets spends one more turn. What the list holds depends on the agent's honesty and judgment, and an entry dropped by mistake when work returns is lost from the card. The user is never held back by it. Results stored before, and agents whose tools are older than Alondra, go on without a list.

## Confirmation

`delivery-card.own-decisions`.
