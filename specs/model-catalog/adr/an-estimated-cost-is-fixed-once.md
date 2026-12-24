+++
title = "An estimated cost is worked out once and kept apart from the cost a provider gives"
component = "model-catalog"
+++

## Context

Claude Code reports the cost of each session. Codex and Antigravity report tokens only, so their tasks had no cost and the totals of the metrics left them out. A cost worked out again each time it is shown would change the past whenever a price changes.

## Decision

Alondra stores an estimate beside the tokens, in a field of its own, never in the one that holds the cost a provider gives. It is worked out when the task ends, with the price of that moment, or once with the first price that appears when there was none. After that only tokens spent later add to it. What Claude Code reports is never recalculated. Every place that shows an estimate says so, and the totals of the metrics include it and say how much of them it is.

Tasks that ended before this version are priced once, with the price known at that first start. Antigravity tasks that ended before it have no cost, because their tokens were never stored.

## Consequences

Totals of past periods go up once, when the earlier Codex tasks are priced. A task priced with a wrong price keeps it. Tasks already added up into their week can no longer be priced one by one. An earlier Alondra ignores the new fields and shows those tasks with no cost, as before.

## Confirmation

"model-catalog.estimated-cost" and "metrics-report.estimated-costs".
