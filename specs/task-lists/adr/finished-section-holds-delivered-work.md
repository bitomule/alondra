+++
id = "finished-section-holds-delivered-work"
title = "Ended work splits into Delivered and Cancelled, ordered by when it ended"
status = "accepted"
date = "2026-11-29"
supersedes = []
superseded_by = ""
+++

## Context

The Tasks list had one Completed group that mixed delivered and cancelled requests and listed
them in the order of their ids, which are random, so the oldest work could sit at the top.
iPhone apps already installed look for that group by its id, `finished`.

## Decision

Ended work is two folded groups. `finished`, titled Delivered, holds the requests with at least
one delivered task; `cancelled`, titled Cancelled, holds those whose ended tasks were all
cancelled and the ones withdrawn before they had a task. Each opens 20 requests at a time with
the key `tasks?section=<group>&after=<n>`. A request ends when its last task last changed state,
read from the history the daemon already keeps; with no recorded change it goes by when it was
asked. Each group lists the request that ended last first, ties by request id, and each row
shows when the request ended. Nothing new is stored.

## Consequences

The terminal, the iPhone and the Mac show the two groups. An iPhone app older than this change
keeps showing Delivered under its old title and does not show Cancelled until it is updated.
The action that clears ended work sits in the header of both groups and clears both.

## Confirmation

The scenarios of `task-lists.finished-sections` and the captures of the three clients.
