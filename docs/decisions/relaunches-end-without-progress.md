+++
id = "relaunches-end-without-progress"
title = "A task's hosts run out without progress, and only progress or the user give them back"
status = "accepted"
date = "2026-12-13"
supersedes = []
superseded_by = ""
+++

## Context

A task whose session never opened looped for six days: every new host ended with exit code 0 before Claude said anything, its lifecycle contradicted the host, and a host that resumed the same session took its place. After 10 ends the owner gave up, but the task was not held on a card and a takeover Alondra started by itself put the count back to zero, so it started again, 2393 hosts in all. It held one of three node slots the whole time while it read as not started, and nobody was told.

## Decision

The count of a task's host ends without progress goes back to zero only on a finished turn, a host Alondra stopped on purpose, or the user's answer to the task's card. Takeovers Alondra starts by itself (a daemon restart, an owner that ended, a message) keep it. The limit of silent hosts also applies to a session that never opened. When the hosts run out the task goes on in a new session with the handover; when that one runs out too, the task stops on one card that offers to move it to another account or cancel it. A task held on that card is taken over by nothing automatic and holds no slot. The task's state and its slot are read from the same lifecycle reading: a task Alondra is starting reads as running and holds a slot.

## Consequences

A loop costs at most two rounds of hosts and ends on a card the user sees. A task whose hosts truly flap across many daemon restarts stops sooner than before. A task that is starting shows as running in the task list and the API, not as not started.

## Confirmation

`session-recovery.endless-relaunch`.
