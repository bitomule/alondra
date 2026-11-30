+++
id = "the-usage-header-names-a-stopped-account"
title = "The usage header names a stopped account, in yellow while work goes on"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

The header described each provider by its best account, so it read over today's pace while another account of that provider was stopped at its limit.

## Decision

While a provider can still work, the header names its stopped account and stays yellow. Red is kept for a provider whose new work waits. How Alondra chooses accounts and when work waits do not change.

## Consequences

A signed-out account stays in the header until it is signed in or disabled. The header can read yellow while new work starts at once.

## Confirmation

`account-usage.header`.
