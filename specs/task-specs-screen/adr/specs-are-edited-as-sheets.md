+++
title = "The specs of a Probata project are edited from their map as sheets, and their text is the advanced view"
component = "task-specs-screen"
supersedes = "a-probata-map-is-read-and-edited"
+++

## Context

The map of a Probata project was decided without an editor: agents write the specs and the user asks them for changes on the nodes of the map. It was then decided that a changed file shows only the lines that change, and that a map too large for a screen, which holds at most 744 KB, is shortened, so that a card never leads to a screen that cannot be opened. Splitting the largest components of this repository, which moves 1062 rules and 39 decisions, takes 622 KB once shortened, before anything to edit is added. The user also asked to edit any spec file by hand without losing the way to ask the agent. The first editor showed the file as code, with line numbers, keywords and completion of tags: whoever edits a spec had to know its syntax. The user asked for an intuitive interface instead, and chose, among a sheet on the map, a step by step assistant and a document, the sheet; to keep the text as an advanced view; to cover scenarios, decisions and states; and that the iPhone and the Mac edit in the same way. The actions to edit take room on every node, and in a change of that size there are fewer than 80 KB left for them.

## Decision

The map holds what Probata gives and nothing Alondra works out: the tree, the marks with what was there before, the counts, the states, the tests and the files that implement each scenario. Alondra keeps that reading with the task, puts it in the user's language and draws it. Probata marks a component or a spec only for what changes in itself, so Alondra adds up the marks Probata gave to what is under each one and says that count: it only counts them and never decides what changed. When the map lacks something else, the change is made in Probata and Alondra shows it.

A changed file shows its changed lines with three lines around them, in every change, large or small; a new or removed file is shown whole. A decision that changes component is moved, as a scenario is, and says where it was.

Only when the whole map takes more than 700 KB is it shortened. Scenarios and decisions that are unchanged or only moved keep their title, their mark, their state and where they were, without their steps, their text or what they rest on; a scenario that moved together with its spec leaves where it was to the spec. The lists that repeat the tree are left out. What changes is never left out.

In a shortened map, the specs, scenarios and decisions that are unchanged or only moved, the files and the components the change does not touch repeat neither the action that asks for a change nor the ones that edit. The map holds each of those actions once, and the terminal offers on the selected element the ones that element admits: a file is only edited, a decision the project already had is replaced, and a scenario, a spec or a component is renamed or taken out. The size counts what editing takes whether the client has the editor or not, so every client gets the same map. A change whose map does not fit even so is refused when an agent proposes it, and when the user applies it as an edit.

Each node of the map of a task under way offers two ways to change it: asking the agent, and editing the file it comes from. Editing turns the panel where an element is read into its sheet: named fields, one line per step, tables, and lists to choose from. Scenarios, specs, decisions and state machines have a sheet; anything else, and a file that cannot be read, opens as text. A sheet keeps nothing of its own: it is read from the text of the file and each change rewrites only the lines of what changed, so the sheet and the text are two views of one edit and nothing the sheet does not know is lost. Reading and writing a sheet, and the commands that add, rename and take out, are one library without screen, disk or network, which the terminal, the daemon and later the apps share. The problems are Probata's; Alondra says the common ones in plain words, beside their field and with a way to put them right, and the others as Probata does.

The terminal links the Probata library, the same one the daemon links, and with it checks, completes and explains while the user writes. The daemon reads the edit again to preview it and to apply it, and that reading is the one that counts. The commands that add, rename and take out rules, decisions and components are actions the daemon puts on the map: it changes the text of the edit, so every client can offer them.

A client says that it has the editor with a capability of its own, `spec_editor`. One that lacks it keeps the map as it was, and can still discard an edit that waits. The terminal has it today; the iPhone and the Mac get the same sheet, not an editor of their own, in a change of theirs.

## Consequences

Every line that changes is read before it is approved. While the task is under way, the whole text of any spec file is read in the editor; in a client without it, and once the task has ended, the whole text of a changed file and what a shortened map leaves out are read in the repository. In the terminal a change can be asked for, and an edit begun, on any element of the map. On the iPhone and the Mac, while they offer only the actions of the selected element and have no editor, in a very large change it is asked for on what changes, on a component of the change or on the summary. A change larger than the limit is proposed, or edited, in parts.

There are two ways to edit to maintain, and the sheet has to be taught whatever the language of the specs gains; until then it shows it as something it does not write, and the text covers it. A title written in the sheet renames, with its references. An edit is known by element and field, which is what a later change needs to join two edits of one file.

The map says the same as Probata's own commands, and the editor knows as much as Probata does: it completes and explains `.feature` files, and only checks the others, until Probata gives more. When the terminal and the daemon hold different versions of Probata, the editor only writes text and the check waits for the preview. The terminal grows by the library, which its program already holds. A decision the project already has is replaced by another and never edited by a command, as Probata asks. The prose of a spec and a mark on each step are still missing from the map. Projects of the previous engine keep their cards and their forms.

## Confirmation

`task-specs-screen.probata-map`, `task-specs-screen.large-maps`, `task-specs-screen.edits-on-the-map`, `task-specs-screen.spec-sheet`, `task-specs-screen.state-sheet`, `task-specs-screen.spec-editor`, `task-flow.probata-map` and `task-flow.spec-edits`.
