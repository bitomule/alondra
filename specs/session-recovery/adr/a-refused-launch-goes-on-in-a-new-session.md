+++
title = "A host launch refused for a cause that repeats goes on in a new session, and then asks the user, never with Try again"
component = "session-recovery"
+++

## Context

On 21 December an Antigravity task resumed with no host of its own and every launch of its new host was refused before the host process started: its startup data exceeded the 64 KiB the daemon and the host accept. The refusal reached the owner as a host that could not be reached, so the user got the card "Alondra could not resume its session" with "Try again". Trying again rebuilt the same startup data and failed the same way, and the task could only leave the inbox when someone cancelled it. Session recovery already handles a session Claude never starts in: a new session first, then a card with other accounts and cancel, never "Try again".

## Decision

The user decided on 21 December 2026: a launch Alondra refuses before starting the host process, because its startup data is empty or exceeds the limit, is a typed fact with its cause, decided on the error's type and never on its text. The task goes on by itself in a new session that starts from the task's files, as after a reset. If the launch of that new session is refused too, the user gets one card that says what failed and offers to move the task to another signed-in account of the same provider, which the user picks, or to cancel it. Alondra never moves the task to another account without asking, because another account can change who pays and which organization sees the work.

## Consequences

A refused launch costs the task its native conversation but not its work, and nobody is asked unless the new session fails too. This is the only card about a host that does not start: a host that started and does not answer counts as one more failure in a row and follows `a-host-never-ends-silent`, with no card. Cards written by the previous version keep their "Try again", which now runs the same path and starts the new session.

## Confirmation

`session-recovery.refused-launch`.
