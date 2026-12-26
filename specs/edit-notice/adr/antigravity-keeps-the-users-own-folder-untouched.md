+++
title = "Alondra adds its Antigravity hook only to the account folders it keeps"
component = "edit-notice"
+++

## Context

Antigravity reads its hooks from the folder of the account, from the project or from a plugin. Accounts added in Alondra have a folder of their own. The account of the system uses the folder the user also uses outside Alondra. A hooks file in the project would be a change in the user's repository.

## Decision

Alondra writes its hook only in the account folders it keeps, next to any hook already there. The hook does nothing in a session Alondra did not start. On the account of the system the notice goes at the start of the next message the agent gets. The user decided on 2026-12-26 that Alondra does not touch their own configuration.

## Consequences

On the account of the system the notice can come after the agent has finished its change.

## Confirmation

The scenarios of "edit-notice.providers" that start with Antigravity.
