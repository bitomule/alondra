+++
title = "The runs of a schedule say where its next review starts"
component = "failure-review"
+++

## Context

Each review of repeated failures has to go on where the one before ended, without missing a task or
reading one twice. The agent could keep a mark in a file or in the repository, but a mark can be
lost, can be forgotten by the agent, and would be public in a public repository. Alondra already
keeps each run of a schedule, when it started and the task it made.

## Decision

Alondra works the period out from the runs. It starts when the last earlier run of the same schedule
and project started, leaving out those that never started or whose task was cancelled, and ends when
the present run started. Without one it covers the last 30 days. A task belongs to the period it
ended in. No mark is stored, and a review is not told apart from any other schedule.

## Consequences

A review that waits for the user does not stop the next one, which starts after it. Cancelling a
review makes the next one read its cases again. A schedule made anew starts with 30 days.

## Confirmation

The rules of `failure-review/window`.
