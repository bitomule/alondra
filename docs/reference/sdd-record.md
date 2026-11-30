# The record of spec-driven work

What Alondra keeps about each ended task to judge whether specs pay off and which model should
implement them. The specs under `specs/sdd-record/` are the source of truth; where this page
disagrees with one, the spec wins.

## What the record may reach
<!-- section: sdd-record.boundary-overview explains: sdd-record.boundary -->

The record only keeps and compares what Alondra already stored about tasks. The one place it acts
is the trial that picks the implementer's model for the tasks in it.

## One record per ended task
<!-- section: sdd-record.task-record-overview explains: sdd-record.task-record, decision:sdd-records-are-kept-forever -->

When a task ends, done or cancelled, Alondra writes its record: whether it had specs and at what
level, whether it went in stages, when it was created, first delivered and done, the validation
rounds it took and the unmet validations they found before its first delivery, the changes of its
specs asked and approved, the times its delivery was sent back, whether it was reopened, and the
later tasks that fix it. Nothing is estimated: what Alondra does not have is empty. A reopened task
updates its record when it ends again. The record is never pruned, unlike the other metrics. Tasks
that ended before the record existed get one from what is still stored; when their usage per
session is gone, their cost per role is empty and only their cost per model remains.

## Model, effort and cost of each stage
<!-- section: sdd-record.stage-costs-overview explains: sdd-record.stage-costs -->

Each record has one entry per role: author, implementer and validator in a task in stages, a
single entry otherwise. Each says the model, effort and provider, how many agents ran in it, the
four kinds of tokens and the cost. Two roles on the same model keep their own figures; a role that
ran on two models is "mixed" and lists each.

## Reading the records
<!-- section: sdd-record.query-overview explains: sdd-record.query -->

`alondra metrics specs [--period 7d|30d|90d|all] [--json]` lists the records of the period and two
comparisons: by specs level (no specs, none, light, full) and, for tasks with approved specs, by
the implementer's model. Every group gives its count, the median and average cost, the median time
to delivery, the average validation rounds, unmet validations caught, spec changes and sent-back
deliveries, the share of tasks with rework (reopened or fixed later) and the share that were clean
(none of that and never sent back). A task with unknown cost stays out of the cost figures only. A
group with fewer than 20 tasks says it is not enough to compare.

## A task that fixes another
<!-- section: sdd-record.rework-link-overview explains: sdd-record.rework-link -->

The orchestrator names the earlier task when it creates a task to fix what that one delivered.
The earlier task's record counts each fix and its cost. A fix of a task that does not exist or has
delivered nothing is refused.

## The Sonnet and Opus trial
<!-- section: sdd-record.implementer-trial-overview explains: sdd-record.implementer-trial, decision:implementer-trial-alternates-sonnet-and-opus -->

The next 40 tasks approved with specs at level light or full alternate their implementer between
Sonnet and Opus at the same effort, Sonnet first. The count survives restarts and a task keeps its
arm across relaunches. Tasks whose model the user chose, whose specs are at level none or whose
account lacks the arm's model stay out and take no place. After 40 the trial ends by itself.
