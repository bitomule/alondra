+++
title = "In a Probata project the map of a task's specs holds only what Probata reads"
component = "task-specs-screen"
+++

## Context

The map of a task's specs was built for the previous engine: Alondra read the spec files itself and worked out the tree, how each step changed, the counts and the states. Probata now reads the specs of a project and already gives the tree, the change marks and the states as data. Working them out again in Alondra would give two answers to the same question, and they would drift apart. Its specs are also written by agents and approved by the user, not edited by hand.

## Decision

In a project whose specs Probata reads, the map holds what Probata gives and nothing Alondra works out: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario. Alondra keeps that reading with the task when the specs are proposed and when they are delivered, puts it in the user's language and draws it. Probata marks a component or a spec only for what changes in itself, so Alondra adds up the marks Probata gave to what is under each one and says that count: it only counts them and never decides what changed. When the map lacks something else, the change is made in Probata and Alondra shows it. The map has no editor: the user asks for changes on its nodes. Every changed file can also be read whole as text, so what Probata's views do not show is never approved unseen.

## Consequences

The map says the same as Probata's own commands. A component or a spec with a change under it never says that it is unchanged, and the components add up to Probata's count of the whole change. The prose of a spec and a mark on each step are missing until Probata gives them. What a component owns or regenerates, its suites and the reference prose are gone, because Probata has none of them. A client says that it draws this map with a capability of its own, `probata_map`, so projects of the previous engine keep their cards and their editor. Tasks stored before the map show their files as text.

## Confirmation

`task-specs-screen.probata-map` and `task-flow.probata-map`.
