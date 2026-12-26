+++
title = "In a Probata project the map holds only what Probata reads, and the specs are edited from it"
component = "task-specs-screen"
supersedes = "a-probata-map-holds-only-what-probata-reads"
+++

## Context

The map of a Probata project was decided without an editor: agents write the specs and the user asks them for changes on the nodes of the map. The user then asked to edit any spec file by hand, with the help a code editor gives, without losing the way to ask the agent.

## Decision

What the map holds does not change: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario are what Probata gives. Alondra keeps that reading with the task, puts it in the user's language and draws it. Probata marks a component or a spec only for what changes in itself, so Alondra adds up the marks Probata gave to what is under each one and says that count: it only counts them and never decides what changed. When the map lacks something else, the change is made in Probata and Alondra shows it. Every changed file can also be read whole as text.

Each node of the map of a task under way offers two ways to change it: asking the agent, and editing the file it comes from. The editor works on the text of the spec files, never on forms of its own. The terminal links the Probata library, the same one the daemon links, and with it checks, completes and explains while the user writes. The daemon reads the edit again to preview it and to apply it, and that reading is the one that counts. The commands that add, rename and take out rules, decisions and components are actions the daemon puts on the nodes: it changes the text of the edit, so every client can offer them.

A client says that it has the editor with a capability of its own, `spec_editor`. One that lacks it keeps the map as it was, and can still discard an edit that waits.

## Consequences

The map says the same as Probata's own commands, and the editor knows as much as Probata does: it completes and explains `.feature` files, and only checks the others, until Probata gives more. When the terminal and the daemon hold different versions of Probata, the editor only writes text and the check waits for the preview. The terminal grows by the library, which its program already holds. A decision the project already has is replaced by another and never edited by a command, as Probata asks. The prose of a spec and a mark on each step are missing from the map until Probata gives them. Projects of the previous engine keep their cards and their forms.

## Confirmation

`task-specs-screen.probata-map`, `task-specs-screen.edits-on-the-map`, `task-specs-screen.spec-editor` and `task-flow.probata-map`.
