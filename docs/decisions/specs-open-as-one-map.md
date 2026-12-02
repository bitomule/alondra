+++
id = "specs-open-as-one-map"
title = "A task's specs open as one map the daemon builds, on every card about them"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

A task's specs were drawn four ways: in a card's detail, in the generic reader Enter opened, in the editor reached from the task, and on the delivery card. Each was one long scroll of spec sheets after the plan's text. Nothing said which components the specs touched or what those components own and depend on, a boundary's facts were dropped in the reader, reference prose came as raw text, and there was no way to go from an overview to one scenario.

## Decision

The daemon builds a task's specs as one map: a summary, the components they touch with their boundary and all their specs, each spec with its scenarios, then the decisions and the reference prose. Every count, word, change mark, validation state, order and allowed action is the daemon's; the terminal, the iPhone and the Mac only draw the map and move through it without asking the daemon again. A card about specs (a plan, a final delivery, a change to approved specs) holds that map as its first tab and its own text as the second, and the task's detail opens the same map. While the plan waits, the specs are edited from the map's nodes. A client gets the map only when it announces the capability `spec_map`; in a project without specs nothing of it appears.

## Consequences

One builder decides what every client shows, and it is tested once. The separate list of what to edit and the specs inside the generic reader go away for clients that draw the map; clients that do not announce it keep the screens they drew before until they are updated. The map reads only what Alondra kept with the task, so the components need to be kept with the specs (`a-task-keeps-the-components-its-specs-touch`).

## Confirmation

`task-specs-screen.map`, `task-specs-screen.from-cards` and `task-specs-screen.editing`.
