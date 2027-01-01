---
title: A press on an agent's button is the permission for what the button says
---

## Context

A user who wants to try a delivery asks its agent for things Alondra cannot do, such as installing the app on a phone. The only way was to request changes, which takes the delivery away. An agent knows what its work allows, and may also know how to publish or deploy it, which agents are told never to do on their own.

## Decision

The agent that delivers may offer buttons of its own. Alondra never does what a button says: it asks the agent that delivered, on the delivered commit, while the delivery stays open. The press is the user's permission for what that button says and for nothing else, publishing and deploying included. A button that reaches other people is declared so by its agent and asks the user to confirm. Merging stays with the button that accepts the delivery, and no agent installs or restarts Alondra on the user's Mac. Alondra keeps each press as a run with one closed state, and never starts a run again by itself after its agent took it, because what it does may not be repeatable.

## Consequences

Work the user has not accepted can reach other people when the user confirms it. Whether a button is declared as one that reaches other people depends on the honesty of its agent: Alondra checks the shape and never reads the words, and no command is blocked. A code change needed on the way becomes a new delivery, whose buttons the user presses again.

## Confirmation

`delivery-card/agent-actions` and `delivery-card/ActionRun`.
