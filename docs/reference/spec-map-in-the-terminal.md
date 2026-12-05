# The map of a task's specs in the terminal

How the terminal draws and edits the map of a task's specs. The specs under
`specs/task-specs-screen/` are the source of truth; where this page disagrees with one, the spec
wins.

## Drawing and moving through the map
<!-- section: task-specs-screen.navigation-overview explains: task-specs-screen.navigation, task-specs-screen.boundary, boundary:task-specs-screen -->

The terminal announces that it draws the map and draws it as the daemon builds it. A header says
the stage, the summary line counts what changes, the tree of components, specs and scenarios sits
on the left and the detail of the selected node on the right. Every node says how it changed with a
mark and a word, never by colour alone. Diagrams are drawn as boxes and arrows; mockups are drawn
as images in terminals that can (Ghostty, Kitty, iTerm2) through the terminal's one piece for
images, and as a line that o opens anywhere else.

j and k move, l and Enter open, h closes or goes up, / finds a node by its title and Esc goes
back. Moving never asks the daemon for anything: only an action does. A new version of the map
keeps the selection, or selects the closest node still there. Below 100 columns the tree and the
detail take turns at the full width.

In the Inbox, a plan card shows its plan and, under it, its specs folded: the summary line and one
line per component and spec. Enter, or its button "Edit the specs", opens the map itself; there is
no separate list of what to edit, and every node of a large map can be reached.

## Editing inside the map
<!-- section: task-specs-screen.editor-overview explains: task-specs-screen.editor -->

Pressing e on a node keeps the tree on the left and turns the right side into its editor. The
editor starts with where the node lives (the component and what it owns, the spec, the scenario)
and the explanation of its spec, so a scenario is never edited blind. A scenario's steps are rows
in the lanes the map shows (Given, When, Then in the user's language): a adds a row under the
selected one, x removes it, J and K move it, and no Gherkin keyword is typed. Saving shows the
change at once, marked as saving until the daemon applies it; a refusal reopens the editor with
everything typed and the daemon's message by the field. Esc leaves, asking first when something
changed.
