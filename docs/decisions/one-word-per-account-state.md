+++
id = "one-word-per-account-state"
title = "An account state has one word on every screen"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

The usage screen called an account disabled while the detail of a task said the same provider had no quota or session and would be back in two days. A reader cannot tell that both mean one state, or what to do about it.

## Decision

A screen that speaks of an account or of a provider's accounts uses the same word for the same state: at its limit (no room), signed out, disabled, paid per use, not checked yet, not measured. A return time is said only for a state that ends by itself. A figure that does not exist is never drawn.

## Consequences

A new screen takes its words from the states, not from the sentence that explained an earlier decision.

## Confirmation

`account-usage.account-row` and `account-usage.unavailable-provider`.
