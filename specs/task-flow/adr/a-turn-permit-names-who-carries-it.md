+++
title = "A turn's permit exists only with the one that carries it to the node"
component = "turn-permit"
+++

## Context

On 2026-12-31 a task kept a message undelivered for more than 18 hours while it used one of four slots, with more than 50 tasks in the queue. The gate told its turn to go on and recorded that as done; the owner of the hosts was asked once to start one, found that the task's worktree was being moved, and did nothing and said nothing. The move failed seconds later. The gate took the turn as already told, so it never looked at it again: only a new message, a pause or a restart did. The same happened each time Alondra restarted, because the same change started both the move and the turn. Other tasks stayed the same way until a restart, held by a sign-in card or by a change of session that was given up.

The gate and the owner of the hosts each decided with their own conditions, and the state "told to go on, with nobody carrying it" could be stored.

## Decision

A permit names its carrier: the owner of the task's host or the takeover that starts one. Asking for a host answers either with that carrier or with what holds the execution, from a closed list, and only the first makes a permit. Each kind of hold says which fact ends it, and that fact makes the gate look again. A carrier that ends with the input unread returns the turn to the wait. The daemon and the machine model run the same code for the permit.

## Consequences

A turn told to go on with nobody carrying it cannot be built, so nothing repairs it and no clock looks for it. A new kind of hold does not compile until it says what ends it. Permits are not stored: after a restart every pending turn waits and the gate decides again. When a task owns, lends or frees its slot does not change.

## Confirmation

The property of the machine model that every permit names a running carrier, which fails with the earlier bookkeeping, and the tests of each kind of hold with the real gate and host owner.
