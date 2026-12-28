+++
title = "A card about specs opens on its summary, and its specs open from a button"
component = "task-specs-screen"
supersedes = "specs-open-as-one-map"
+++

## Context

Every card about a task's specs opened on their map as its first tab, with the card's own text as the second. Someone deciding on the card met the whole tree of components, specs and scenarios before reading what changes and why.

## Decision

A card about specs holds no tab and no map. A plan card opens with the author's summary, then holds its plan, one line with the counts of the map and a button to the specs. The card of a change and the card of a lasting decision are their summary, and a final delivery keeps its rows per spec, each with that same button. The button opens the map the daemon builds, on its summary when a waiting plan has one and otherwise on the first thing that changes (on a delivery, the first scenario not validated), with its parents open. The map is still one, built by the daemon and drawn by every client; it also lists the components the task does not touch and gives each changed spec file its unified diff. The changes a user asks for are still made on the nodes of the map, and a waiting card says how many are unsent and sends them.

## Consequences

A card is read without the specs, and reading them is one more step. A lasting decision keeps what Probata reads of it, to have a map to open. A terminal that predates this cannot ask for a change on a passage of a card that has no tab.

## Confirmation

`task-specs-screen.from-cards`, `task-specs-screen.map`, `task-specs-screen.requested-changes` and `spec-summaries.card`.
