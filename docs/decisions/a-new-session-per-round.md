+++
id = "a-new-session-per-round"
title = "Each round of an implementer or a validator is a new session"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

On 2026-12-08 the user reported an agent reused for several pull requests that reached 603 turns and 366 thousand tokens of context, about 120 million tokens. Alondra's own records show sessions of 699, 681, 612 and 592 turns in the week before, each started from a handover and then resumed up to nine times over a day. A change of role already starts a new session, but a validator whose commit moved, an implementer that gets work back while it still holds the task, and a task without stages carry on in the same conversation. Every turn re-reads that whole conversation. The user decided that implementers and validators start a new session per round or phase with the handover, and never stretch the same conversation across rounds; there is no cap on context.

## Decision

Every time work comes back to an implementer, or goes to a validator again, Alondra starts a new session from the handover packet. A task without stages does the same when delivered work comes back. Inside a round the session goes on.

## Consequences

A new round pays for reading its packet once instead of re-reading a long conversation on every turn. What a new session needs from the round before has to be in the packet: the task's records, the failed validations and what came back.

## Confirmation

The scenarios of "stage-handover.fresh-session", and the figures "Turns per session (median)" and "Sessions over 300 turns" of "metrics-report.token-spend" against their baseline.

Baseline, over the 110 tasks merged from 2026-12-02 to 2026-12-09: a median of 45 turns per session over 511 sessions, 18 of them over 300 turns, and 71.5 million tokens per merged task.
