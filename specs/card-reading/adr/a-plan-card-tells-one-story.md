+++
title = "A plan card tells one story: what changes, what was chosen without asking, what will be done, and the details folded"
component = "card-reading"
+++

## Context

A plan card said on its face the first five points of the plan, each cut at 100 characters, and "and 3 more". Opened, it repeated those cut points above the whole plan, said the headline twice, put a hint on how to ask for changes and a line about whose words these are between the parts, and offered the specs with two buttons. What the agent had decided by itself (a limit, a number, what stays out) was scattered through the plan, so it was approved unseen.

## Decision

The face says what changes and why, whole, and how many things the agent chose without asking. The opened card has one order: what changes, why and the block that shows it; what the agent chose without asking; what will be done; the details, folded. Each thing is said once, and the buttons and the hint stay below.

Alondra finds the parts by the structure of the plan's Markdown and never reads its words. What the agent chose is the list inside a callout that starts with "[!IMPORTANT]", which GitHub also draws. The details are the sections after the last point of the checklist. Alondra refuses no plan for lacking choices or for being long: the guides of the agents ask for it.

A final delivery follows the same idea: its summary and what needs the reader's attention are open; what is all right is folded.

A card names everything it speaks of, and never how many more there are.

## Consequences

The points of a plan are read only in the opened card. An agent that does not mark its choices leaves them in the text, as before. A plan stored earlier reads whole, with the sections after its last point folded. An older app shows the folded parts open. The choices of a delivery will take the same place and look.

## Confirmation

`card-reading.plan-face`, `card-reading.plan-detail`, `card-reading.whole-lists`, `delivery-card.folded-parts` and `spec-summaries.guidance`.
