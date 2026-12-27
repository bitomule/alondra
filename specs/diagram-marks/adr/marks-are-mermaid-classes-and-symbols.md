---
title: A change in a diagram is a Mermaid class and a symbol anyone can read
---
## Context
A diagram that explains a change must show what is added, changed and removed in one drawing. The same text is drawn by the iPhone app, the Mac app, the terminal and GitHub, and read aloud by VoiceOver. Colour alone is lost without colour and to many readers.

## Decision
A box of a flowchart, a state or a class is marked by the Mermaid class "added", "changed" or "removed", declared with "classDef". Its text carries the symbol "+", "~" or "−". An arrow is marked by the same symbol at the start of its label. A diagram that declares none of the three classes marks no box and no arrow. A sequence diagram, which has no such classes, carries the symbol at the start of the message text. Only standard Mermaid is used.

The apps paint their own colours for each mark, in light and in dark, and ignore the colours written in the "classDef". GitHub paints the written ones.

## Consequences
The symbol survives every renderer. A classDef of one of those three names now has a meaning. Groups of boxes (subgraphs, composite states, namespaces) take no mark.

## Confirmation
The rules of "diagram-marks" and the dependency rules of the map of a task's specs.
