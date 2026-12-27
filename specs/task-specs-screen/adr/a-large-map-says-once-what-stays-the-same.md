+++
title = "The map of a Probata project shows what changes in full, and says once what stays the same when it is very large"
component = "task-specs-screen"
supersedes = "a-map-shows-what-changes-and-always-opens"
+++

## Context

The map of a Probata project left out, over 700 KB, only the steps of the scenarios that are unchanged or only moved. Splitting the largest components of this repository moves 1062 rules and 39 decisions to 45 new components. Drawn that way its map takes 1330 KB: the decisions that only move are written out whole, and every element repeats where it was, lists what the tree already shows and holds the action that asks for a change. Leaving out the text of those decisions alone still leaves it at 1111 KB, so the change could not be proposed. Drawn as decided here it takes 622 KB.

## Decision

The map still holds what Probata gives and nothing Alondra works out: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario. Alondra adds up the marks under a component or a spec, keeps the reading with the task, puts it in the user's language and draws it, and the user asks for changes on its nodes. A changed file shows its changed lines with three lines around them, in every change, large or small; a new or removed file is shown whole. A decision that changes component is moved, as a scenario is, and says where it was.

Only when the whole map takes more than 700 KB is it shortened. Scenarios and decisions that are unchanged or only moved keep their title, their mark, their state and where they were, without their steps, their text or what they rest on; a scenario that moved together with its spec leaves where it was to the spec. The lists that repeat the tree are left out. What stays the same and the files do not repeat the action that asks for a change, which the map holds once for all its elements. What changes is never left out. A change whose map does not fit even so is refused when it is proposed.

## Consequences

Every line that changes is still read before it is approved. The whole text of a changed file, and what stays the same in a very large change, are read in the repository. In the terminal a change can still be asked for on any element of the map. On the iPhone and the Mac, which offer only the actions of the selected element, in a very large change it is asked for on what changes, on a component of the change or on the summary. The clients draw both maps with what they already know, so none of them needs an update. A change larger than that is proposed in parts.

## Confirmation

`task-specs-screen.probata-map`, `task-specs-screen.large-maps` and `task-flow.probata-map`.
