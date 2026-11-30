+++
id = "implementer-trial-alternates-configured-models"
title = "A configured trial alternates the implementer's model across the tasks with approved specs"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

The user wants to test whether, once its specs are approved, a cheaper model implements a task as well as a more capable one. Until now every implementer of a task in stages ran on the model of the user's implementation profile, so there is nothing to compare. Tasks are not chosen at random for specs or stages, so only an assignment Alondra makes itself, inside the same kind of task, gives a fair comparison. Each model also has its own default reasoning effort, so leaving the effort to the model would compare effort as well as model. Alondra knows nothing about any provider's models in its code: which models to compare is the user's configuration.

## Decision

The user's options may configure one implementer trial: its arms, in order, each a provider, a model and a reasoning effort (at least two, each a different model), and how many tasks it takes. Alondra records the configured trial in its domain with the number of tasks it has taken. When a task in stages whose plan was approved with light or full specs passes to its implementer and the trial has room, the implementer runs on the arm whose position is that number modulo the number of arms, the number grows by one and the task keeps the arm, whose model and effort it uses every time it returns to its implementer. A task the due arm cannot run (no connected account offers that model at that effort, the task runs on another provider, or the user chose its implementer's model by hand) goes on with its usual model, stays out of the trial and does not use up a turn. The task's record names the arm's model in "trial_arm". Changing only the number of tasks keeps the count; changing the arms starts a new trial at zero; removing the trial ends it.

The trial the user asked for on 2026-11-30 is configured as data, not code: the arms Claude "opus" then Claude "sonnet", both at effort "high", for 40 tasks.

## Consequences

The implementers on the more capable arm are paid at its price. An arm may run at an effort other than its model's default. The count and each task's arm survive restarts. Once the trial has taken its tasks, implementers go back to the user's profile; a new trial is a change of the options.

## Confirmation

`sdd-record.implementer-trial`, all its scenarios.
