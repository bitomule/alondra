+++
title = "The map of a Probata project shows what changes in full, always opens, and the specs are edited from it"
component = "task-specs-screen"
supersedes = "a-map-shows-what-changes-and-always-opens"
+++

## Context

The map of a Probata project was decided without an editor: agents write the specs and the user asks them for changes on the nodes of the map. It was then decided that a changed file shows only the lines that change, and that a map too large for a screen, which holds at most 744 KB, is shortened, so that a card never leads to a screen that cannot be opened. The user also asked to edit any spec file by hand, with the help a code editor gives, without losing the way to ask the agent. The actions to edit take room on every node, and in a change that moves a thousand scenarios they would take the map over the limit again.

## Decision

The map holds what Probata gives and nothing Alondra works out: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario. Alondra keeps that reading with the task, puts it in the user's language and draws it. Probata marks a component or a spec only for what changes in itself, so Alondra adds up the marks Probata gave to what is under each one and says that count: it only counts them and never decides what changed. When the map lacks something else, the change is made in Probata and Alondra shows it.

A changed file shows its changed lines with three lines around them, in every change, large or small; a new or removed file is shown whole. Only when the whole map takes more than 700 KB does it leave out the steps of the scenarios that are unchanged or only moved, which keep their title and where they were. It does not repeat on them the actions that ask for a change and that edit: the map holds each of those once, and it works on any of those scenarios. What changes is never left out. The size counts the actions to edit whether the client has the editor or not, so every client gets the same map. A change whose map does not fit even so is refused when an agent proposes it, and when the user applies it as an edit.

Each node of the map of a task under way offers two ways to change it: asking the agent, and editing the file it comes from. The editor works on the text of the spec files, never on forms of its own. The terminal links the Probata library, the same one the daemon links, and with it checks, completes and explains while the user writes. The daemon reads the edit again to preview it and to apply it, and that reading is the one that counts. The commands that add, rename and take out rules, decisions and components are actions the daemon puts on the map: it changes the text of the edit, so every client can offer them.

A client says that it has the editor with a capability of its own, `spec_editor`. One that lacks it keeps the map as it was, and can still discard an edit that waits.

## Consequences

Every line that changes is read before it is approved. While the task is under way, the whole text of any spec file is read in the editor; in a client without it, and once the task has ended, the whole text of a changed file and the steps a shortened map leaves out are read in the repository. A change larger than the limit is proposed, or edited, in parts.

The map says the same as Probata's own commands, and the editor knows as much as Probata does: it completes and explains `.feature` files, and only checks the others, until Probata gives more. When the terminal and the daemon hold different versions of Probata, the editor only writes text and the check waits for the preview. The terminal grows by the library, which its program already holds. A decision the project already has is replaced by another and never edited by a command, as Probata asks. The prose of a spec and a mark on each step are missing from the map until Probata gives them. Projects of the previous engine keep their cards and their forms.

## Confirmation

`task-specs-screen.probata-map`, `task-specs-screen.large-maps`, `task-specs-screen.edits-on-the-map`, `task-specs-screen.spec-editor`, `task-flow.probata-map` and `task-flow.spec-edits`.
