+++
id = "no-card-only-asks-to-go-on"
title = "No card asks the user only to let a task go on"
status = "accepted"
date = "2026-12-04"
supersedes = []
superseded_by = ""
+++

## Context

Several of Alondra's own cards asked the user how a task goes on when the only sensible answer was "Carry on": a session that closed mid-way, one that closed again after Alondra resumed it, work after the merge cut by a closed session, a turn Claude Code ended as failed, and a decision Claude Code stopped waiting for. On 2026-11-11 the user said that every such card is a bug: Alondra goes on by itself and does not ask. On 2026-11-23 an update of the service still left one such card on a task.

## Decision

Alondra never opens a card for the user whose only option that moves the task forward is to carry on. Where going on is the only sensible answer, Alondra tells the node to go on by itself. Where going on by itself already failed (a session that keeps closing, a session no host can resume, turns that keep failing past the wakes), the case goes to the orchestrator as a stopped node, and past the limit of stall cases the task waits for the user on the card of a node that stopped, which offers more than carrying on. A card that asks how a task goes on stays only when the user caused the stop (they interrupted or force-stopped it) or must fix something outside Alondra first (a refused sign-in, a request Codex rejects, a context Codex cannot hold).

## Consequences

The user is asked only what they decide. Cards of these kinds stored by earlier versions still decode and still answer as before. A new kind of card that only asks to carry on is refused by the property that runs every machine history.

## Confirmation

`task-flow.no-carry-on-cards`.
