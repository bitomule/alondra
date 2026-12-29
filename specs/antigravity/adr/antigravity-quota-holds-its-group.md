+++
title = "A used-up Antigravity quota holds the task until its group resets"
component = "antigravity-usage"
+++

## Context

A Google-signed-in Antigravity account draws on several quota pools, one per group of models, each
with its own reset time. `agy` reports a used-up quota during a turn as the turn's text, not as an
error, so Alondra used to record the turn as completed with the error as its answer, and the
account kept taking tasks until the next usage reading, up to a day later.

## Decision

The user decided on 2026-11-27: when a turn ends because the quota of its model's group ran out,
the turn does not count as completed; the task waits until that group's reset time and then goes on
by itself. The account keeps taking tasks whose models draw on a group with room. When the reset
time is unknown, the task waits for the next usage reading. The account is held as a whole only when
every group ran out. Accounts billed per use (`api_key`, `cloud_project`) are never held for quota.
The decision is made on a typed signal, never on the text of the turn.

The user decided on 2026-12-21 which signal: a turn `agy` ends `end_turn`
without any usage of the model, and, in the steps that turn added to the session's log on disk
(`conversations/<session id>.db`), Google's error `google.rpc.ErrorInfo` with the reason
`QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`. A Gemini Enterprise account has no usage reading
(`agy` has no quota summary for it) and one pool for every model, so it is held as a whole until that
reset. A turn without usage whose log names no used-up quota is tried again 30 minutes later on the
accounts that have no usage reading (Gemini Enterprise and those billed per use); a Google-signed-in
account waits for its next reading.

A task's group is the pool of the usage reading that lists its model. When no pool lists it, the
task waits as if the account had one group.

## Consequences

Usage is read while nodes on the account run, not only in the daily check. The task's waiting state
names the model whose group it waits for and when it resets.

## Confirmation

`antigravity.quota`, `antigravity.usage`, in its scenarios about a used-up quota, and
`antigravity.conformance/usage-limit-reset-is-a-divergence`.
