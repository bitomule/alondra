+++
id = "sdd-records-are-kept-forever"
title = "The record of each ended task, with its stages, is never pruned"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

Alondra already measures each task, but the measurements fade: usage per session goes 7 days after a task is folded, the metrics per task go after 90 days into weekly totals with no task, and the specs, stages and validation rounds of a task are snapshots with no time per item. Judging whether specs pay off, and whether Sonnet implements approved specs as well as Opus, needs dozens of tasks per group, which takes weeks or months to gather.

## Decision

When a task ends Alondra writes one record of it, with one entry per role it ran with, from the facts it stored: specs level, stages, times, validation rounds, unmet validations before the first delivery, spec changes, sent-back deliveries, reopenings, later fixes, model, effort, tokens and cost. The record and its entries are never pruned. A figure Alondra no longer has is empty, never zero or estimated. Tasks that ended before the record existed get one from what is still stored when the update first starts.

## Consequences

A few kilobytes per task are kept for good. The comparisons can span any period. Tasks whose usage per session was already pruned keep their cost per model but not per role. The record is written by Alondra and read by `alondra metrics specs`; no screen of the apps shows it.

## Confirmation

`sdd-record.task-record`, all its scenarios, and `sdd-record.stage-costs`, all its scenarios.
