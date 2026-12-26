+++
title = "What the user decides opens with a summary its author writes"
component = "spec-summaries"
+++

## Context

Only a change to approved specs, the specs of a plan and a lasting decision had to carry a summary. A plan could start anywhere and a final result was free text: of 69 results kept in December 2026, none had a diagram and 14 had a table. The user had to read a whole card to learn what changed.

## Decision

Every final result carries the summary of `spec-summaries.summary`, with the same format and limits, and its card opens with it. A plan opens with what changes, why and at least one block, written in the plan itself, or with the summary of the specs that go with it, never with both. Alondra refuses what lacks it and tells the agent what is missing. It checks structure and limits, never words. What asks the user for nothing (a progress notice, a result closed without a card) needs none.

## Consequences

An agent spends a little more on each delivery, and one more turn when it forgets. Cards, plans and specs stored before keep reading as they did. An agent that started before an update, whose tools have no such field, still delivers. The specs of a waiting plan open on their summary instead of on the first change.

## Confirmation

`spec-summaries.result`, `spec-summaries.plan`, `spec-summaries.guidance` and `task-specs-screen.map`.
