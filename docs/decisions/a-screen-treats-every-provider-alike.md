+++
id = "a-screen-treats-every-provider-alike"
title = "A screen words and shows every provider the same way"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

Some screens showed an account's quota only for Codex, left Claude out of the list of executions of a task, and worded the card of a provider hold one way for Claude and another for the rest. A reader could not tell a real difference between providers from one that only happened to be coded that way.

## Decision

A screen never words or shows something differently because of which provider it is. A difference between providers is shown only when it comes from a fact the screen reads: the windows an account measures, how it is billed, the state of its sign-in. A provider's name is data in the sentence, never a reason to pick another sentence.

## Consequences

Adding a provider needs no change in the words of a screen. Differences that stay, because they come from facts, are named in the specs that keep them.

## Confirmation

`account-usage.unavailable-provider`, `account-usage.quota-line`, `task-screens.run-list` and `usage-hold.hold-card`.
