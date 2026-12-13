+++
id = "a-signed-out-account-keeps-its-work"
title = "Work that falls on a signed-out account waits for its sign-in instead of moving to another account"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

On 2026-12-07 the sign-in of one Claude account expired at 19:02. Its running tasks waited on a sign-in card, but the orchestrator, a reopened task and the changes of role started on the second Claude account at once, because the account choice skipped the signed-out account and took the next one with room. The second account went from 28 % to 1 % of its 5-hour window by 19:18, and every conversation that moved lost its prompt cache. Signing in again is a quick fix the user makes; a prompt cache belongs to one account and lasts one hour after a conversation's last request.

## Decision

A signed-out account keeps its work. The account choice of every start (a new task, a reopened task, a change of role, the orchestrator's batches) counts a signed-out account in the user's distribution between accounts, by its last usage reading, as if it were signed in. When the distribution gives the work to it, or the work's conversation already runs on it, the start is refused with the code `account_signed_out`, naming the account, and waits: no card, no move to another account. Work the distribution gives to another account with room starts there. A signed-out account Alondra never measured on this Mac, or whose last reading shows its session or week used up, holds no work.

The wait ends on events that already exist, never on a clock of its own: the account check or an answer from Claude sees the account signed in again, and the admission of waiting work runs again. The status header tells the user to sign in.

An account at its usage limit keeps the rule of `a-usage-hold-moves-when-waiting-loses-the-cache`: its work moves only when its cache would be gone by the time the limit resets.

## Consequences

While an account is signed out, part of the new work waits instead of starting on another account, and the orchestrator reads no messages until the user signs in again. No account receives all the work of another at once, and the conversations on the signed-out account keep their cache. A user who wants the work to go on elsewhere turns the signed-out account off in Settings, or moves a task by hand.

## Confirmation

The tests of `usage-hold.signed-out-account-keeps-its-work` refuse the account choice with `account_signed_out` for the account the distribution or the conversation names, choose the other account when the distribution prefers it or the signed-out account was never measured or is used up, and choose the signed-out account again once it is signed in. `account-usage.header/signed-out-detail-asks-to-sign-in` checks the header's wording.
