+++
title = "A Gemini key Google refuses signs its Antigravity account out and holds its tasks"
component = "antigravity-accounts"
+++

## Context

Real `agy` accepts any Gemini API key when asked to authenticate, and reports what Google answers
afterwards as the text of a turn. A wrong, revoked or unfunded key therefore looked signed in, and
every task on it ended "completed" with Google's error as its answer.

## Decision

The user decided on 2026-11-26 that a Gemini API key is checked against Google's public Gemini API
when it is saved and in the daily account check, and on 2026-11-27 that a key Google refuses during
a turn is treated like a refused sign-in. In both cases the account becomes signed out and takes no
more nodes, and a task whose turn the refusal ended waits on the card "Sign in to Antigravity outside
Alondra", whose "I signed in" goes on once the account has a key Google accepts. The decision is made on
a typed signal (an HTTP status of the public API, or a status `agy` reports in a structured form),
never on the text of a turn.

The user decided on 2026-12-25 which errors refuse a key during a turn: HTTP 400 with a reason
`API_KEY_...` (`API_KEY_INVALID`), 401, and also 403 whatever its reason, although a 403 can come
from the project and not from the key. The error is the one Google's answer leaves in the steps the
turn added to the session's log on disk.

## Consequences

The accounts screen says the key was refused. As `agy` accepts any key, a later account check does
not sign the account in again with the same key: only another key or the user's "I signed in" does.
The fake `agy` refuses a key only the way real `agy` does.

## Confirmation

`antigravity.signed-out`, in its scenarios about a refused key. The check of a key when it is saved
and in the daily account check is not built yet: the change that builds it adds its scenario to
`antigravity.account-check`.
