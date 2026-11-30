+++
id = "unavailable-provider-is-recorded"
title = "The provider that could not take a task is recorded as data, never read out of a sentence"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

A task detail explained why a task runs on another provider by recognising the sentences the daemon wrote when it chose the account: one for Codex and one for Claude, each with the provider's name in it. A new provider, or a reworded sentence, would silently lose the explanation, and the code of the detail had to know provider names.

## Decision

When the account of a task is chosen and the provider it asked for could not take it, the task's selection records that provider. The detail reads the record, never the sentence. A selection stored before this change has no record: for it, and only for it, the two sentences the daemon used to write are still recognised, for any provider. A task with no record and any other explanation shows no reason.

## Consequences

The stored selection gains one optional field, written only when a provider could not take the task. A daemon older than this change cannot read a selection that has it. The sentences stay in the stored explanation for people reading the log, but nothing depends on their words any more.

## Confirmation

`account-usage.unavailable-provider`, in its scenarios on the recorded provider, the older sentences and the restart.
