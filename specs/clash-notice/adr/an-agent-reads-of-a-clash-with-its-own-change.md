+++
title = "An agent reads of a clash with the outcome of its own next change"
component = "clash-notice"
+++

## Context

Of the 329 pull requests of this repository merged from 11 to 28 December 2026, 48 (15 %) went back to their agent for a real conflict with main, 70 times in all. Replaying their final heads, 1726 pairs that were open at once changed the same file, which would have told 268 of the pull requests, one of them 109 times, and reached 44 of the 48. Only 216 pairs changed the same lines, which would have told 144 and reached at least 28 of the 48; conflicts solved before the merge may not show in those heads. The merge queue compares components, not files, and only pull requests already accepted, when the work is done.

## Decision

The user decided on 28 December 2026 that Alondra tells the agents that coincide, and on 29 December that a clash is the same lines and not the same file; that the notice informs and the agent goes on; that every task counts until it is merged; and that a clash is told again only for a new file or after the conversation is compacted. The notice goes the way of the notice of the rules of a part: each host already says what its agent changed and adds the text it gets back. Each agent is compared on its own changes and commands, so nothing has to be kept to hand over later, nobody is woken and there is no timer. Git's own three-way join of each file both changed says whether it clashes.

## Consequences

An agent hears of a clash when both have written it, not before, and one that only reads or thinks hears of it with its next command. An agent at rest does not hear of it until it works again. Two agents may both ignore the notice. The order of the merge queue does not change.

## Confirmation

The rules of this component, with two tasks through the daemon, and the same count of pull requests sent back for a conflict over the 18 days after the release against the 48 of 329.
