+++
title = "The orchestrator replaces the model of a started task when its account no longer offers it"
component = "session-recovery"
+++

## Context

A new session runs the task's model and effort as the account's catalog offers them now, and an account that no longer offers them sends the task to "cannot_start" at the first refusal, keeping its model. The task then waits until the account offers the model again or until it is cancelled: a started task's model cannot change, and the error only said that the model was not advertised, without naming what the account offers instead. A model an account retires may never come back, so cancelling was the only way on, and it threw away the task's branch, pull requests and approved plan.

## Decision

The orchestrator's case names the task's model and the models its account offers now. For a started task in "cannot_start" whose model its account no longer offers, update_launch_plan takes another model (and optionally an effort and a reason) that the account offers; the task keeps its account, and the next try starts a new session of that model, whose line says the earlier model is no longer offered. Any other started task keeps its model: a model still offered is refused with "conflict", and a model the account does not offer with "invalid_input".

## Consequences

A retired model is one stop owned by the orchestrator, which carries the task on without cancelling it. The user gets no card for it, and a started task's model still does not change for any other reason.

## Confirmation

`session-recovery.catalog-change`.
