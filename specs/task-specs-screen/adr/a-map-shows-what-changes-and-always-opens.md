+++
title = "The map of a Probata project shows what changes in full, and always opens"
component = "task-specs-screen"
supersedes = "a-probata-map-holds-only-what-probata-reads"
+++

## Context

The map of a Probata project holds what Probata gives, and every changed file could also be read whole, as it is and as it was. Splitting three components of this repository changes one or two lines in 158 files: written out twice they are 1.25 MB, and the map of their thousand scenarios does not fit in the 744 KB a screen may hold, so the card would lead to a screen that cannot be opened.

## Decision

The map still holds what Probata gives and nothing Alondra works out: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario. Alondra adds up the marks under a component or a spec, keeps the reading with the task, puts it in the user's language and draws it, and the user asks for changes on its nodes. A changed file shows its changed lines with three lines around them, in every change, large or small; a new or removed file is shown whole. Only when the whole map takes more than 700 KB does it leave out the steps of the scenarios that are unchanged or only moved, which keep their title and where they were, and does not repeat on them the action that asks for a change, which the map already holds once for all its elements. What changes is never left out. A change whose map does not fit even so is refused when it is proposed.

## Consequences

Every line that changes is still read before it is approved. The whole text of a changed file, and the steps of what stays the same in a very large change, are read in the repository. A change can still be asked for on any element of the map, those scenarios included. The clients draw both maps with what they already know, so none of them needs an update. A change larger than that is proposed in parts.

## Confirmation

`task-specs-screen.probata-map`, `task-specs-screen.large-maps` and `task-flow.probata-map`.
