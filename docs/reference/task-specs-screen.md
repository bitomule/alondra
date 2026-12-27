# The screens of a task's specs

Where the user reads and edits the specs of a task. The specs under `specs/task-specs-screen/`
are the source of truth; where this page disagrees with one, the spec wins.

## The map of a task's specs
<!-- section: task-specs-screen.map-overview explains: task-specs-screen.map, decision:spec-cards-open-on-their-summary, decision:a-task-keeps-the-components-its-specs-touch -->

The specs of a task are one map, built by the daemon and drawn the same way by every client. It
starts with a summary: the stage (plan waiting for approval, approved, delivered) and the level,
how many components, specs and scenarios change and how, one line per component with what it owns
and how many of its specs change, and a diagram of the components and what each depends on. Below
come the components, each with its boundary (what it owns, regenerates and depends on, its stored
data and its suites) and every spec it has: the ones the task changes with their scenarios, the
others by title and number of scenarios. Then the decisions and the reference prose the task
proposes, the prose read as text. Last, closed, the rest of the project: the components the task
does not touch, with their specs.

Every node says how it changed against what the project had, with a mark and a word: + new,
~ changed, − removed, · unchanged. A changed scenario marks the steps it removes and adds, and a
changed spec also holds the unified diff of its file, with three lines of context, which the
terminal shows in a Diff tab beside the spec's detail, switched with Tab. Once a delivery
is validated, each scenario says its state as the delivery card does, and each spec and component
counts them, the ones not validated first. The map opens on the first thing that changes, or on a
delivery on the first scenario not validated.

The map is drawn from what Alondra kept with the task: the changed files, for each component they
touch its boundary and its other specs, and the other components, as they were when proposed. A
task proposed before Alondra kept them says that the boundary was not kept, and has no rest of the
project. A client that does not announce the capability `spec_map` keeps getting the screens it got
before.

## Very large changes
<!-- section: task-specs-screen.large-maps-overview explains: task-specs-screen.large-maps, task-specs-screen.probata-map, decision:a-probata-map-is-read-and-edited -->

In a project Probata reads, a changed file shows the lines that change with three lines around them,
and a new or removed one is shown whole. A screen holds at most 744 KB. When the map of a change
takes more than 700 KB, the scenarios that are unchanged or only moved show their title and where
they were, without their steps; what changes is always shown in full. The map then holds the actions
to edit, rename and take out a scenario once, for whichever shortened one is selected. A change that
does not fit even so is refused when the agent proposes it, and it proposes it in parts; an edit of
yours that does not fit is refused when applied, and its preview lists its files instead of a map.

## Cards about specs
<!-- section: task-specs-screen.from-cards-overview explains: task-specs-screen.from-cards -->

A card about a task's specs holds no map. A plan card shows, after the plan, one line with the
counts of the map, the author's summary and a button to the specs: "Edit the specs" where they are
edited by hand, "See the specs" in a project Probata reads. The card of a change to approved specs
and of a lasting decision show their summary and "See the specs", and a final delivery offers it
under its rows per spec. A waiting card also says how many requested changes are unsent and sends
them. In a project without specs, or for a plan whose level is none, there is no button. While an
edit of the specs waits (below), the plan card and the final delivery card say so and offer to see
it or discard it.

## Editing from the map
<!-- section: task-specs-screen.editing-overview explains: task-specs-screen.editing -->

While the plan waits, the specs are edited from the map itself. Each node offers what it allows,
with a key: e edits it (a spec or a scenario, or one of its diagrams and mockups, chosen from a
short menu when there is more than one), a adds inside it, x takes it out of the plan after
asking, and N changes the level from the summary. The forms are the editor's; the separate list of
what to edit is gone. Once the plan is approved, no node of the map can be edited. A project
Probata reads is edited differently, as the next two sections say.

## Commands on a Probata map
<!-- section: task-specs-screen.edits-on-the-map-overview explains: task-specs-screen.edits-on-the-map, decision:a-probata-map-is-read-and-edited -->

In a project Probata reads, the map is edited from the plan until the task ends, by a client that
announces `spec_editor` (the terminal; the iPhone and Mac apps have no editor). What a node offers
follows the file it comes from:

| Key | Command | Where |
|---|---|---|
| e | Open its file in the editor | a component, spec, scenario, decision or file |
| a | Add the smallest new piece and open the editor on it | the components group, a component, a spec |
| R | Rename it and its references in the specs | a component, spec, scenario, or a decision the task adds |
| R | Replace with a new decision that supersedes it | a decision the project already had |
| x | Take it out, after asking | a component, spec, scenario, or a decision the task adds |

Every command writes into one edit of the task that Alondra keeps apart from its specs until the
user applies or discards it. The preview (v from a card or the map that says an edit waits) is a
map of what the edit changes, with the diff of each file, or one line per error that opens the
editor there. It applies with p, after saying what applying will do, and discards with X. When the
edit cannot be applied yet, the button is disabled and says why.

## The terminal editor of spec files
<!-- section: task-specs-screen.spec-editor-overview explains: task-specs-screen.spec-editor, decision:a-probata-map-is-read-and-edited -->

The editor shows one spec file with line numbers and colours, and under it the problem of the
cursor's line or the explanation of the name there. It checks, completes and explains with the
Probata library the terminal links, over the whole project with the user's text laid over it, in a
thread of its own: writing never waits and sends nothing to Alondra. Completion and explanations
exist for `.feature` files; `.toml` files and decisions get colours and problems. A file over
128 KiB is only read. Diagrams and mockups are not edited here.

| Keys | What they do |
|---|---|
| Arrows, Home, End, PgUp, PgDn, Ctrl+Home, Ctrl+End | Move |
| Enter, Tab, Backspace, Del, Ctrl+K | New line with the same indent, two spaces, delete, delete the line |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+F | Find; Enter goes to the next one |
| Ctrl+Space | List what can be written here; arrows choose, Enter or Tab writes it |
| Ctrl+G, Ctrl+B | Go to the definition and back |
| Ctrl+N | Next problem |
| Ctrl+O | Open another spec file |
| Ctrl+P | Save and see the preview |
| Esc | Close a list or a search, else save and go back |
| Ctrl+C | Save and quit |
| F1 | These keys |

The text reaches Alondra only on leaving the editor or asking for the preview. A save that does not
arrive is kept and sent again, and quitting before it arrives asks first. When another terminal
saved the same file meanwhile, the editor asks which text to keep (1 or 2). What was written since
the last save is lost if the terminal is killed.

The terminal and the daemon each say which Probata they link (`PROBATA_VERSION`). When they differ,
the editor still writes and colours, turns off problems, completion and explanations, says so, and
leaves the reading to the preview.

## Opening a task's specs from its detail
<!-- section: task-specs-screen.from-task-detail-overview explains: task-specs-screen.from-task-detail -->

The detail of a task with specs always has one button to them, in the terminal, the iPhone app
and the Mac app. While the task's plan waits for approval the button is "Edit the specs" and opens
the map of the proposed specs, where they are edited. Once the plan is approved it is "See the
specs" and opens the same map read only, marked new or changed against what the project had, never
as raw Gherkin. In the terminal both use the key e, so the same key always opens a task's specs.

The screen is drawn from the specs Alondra stored with the task, never from the worktree, so a
completed or cancelled task still shows what it promised after its worktree is gone. A task with
no proposed or approved specs has no button.

When the implementer asked to change the approved specs and that change waits for the user, the
screen opens with a notice that links to the change's card. The change is decided there; the
screen keeps showing what is approved until it is.

## What the screens may reach
<!-- section: task-specs-screen.boundary-overview explains: task-specs-screen.boundary, boundary:task-specs-screen -->

The screens are drawn from the domain's state alone, never from a worktree, a program or the
network. They declare two components with specs they depend on: the spec engine, and the
summaries of specs, because a card about specs is drawn as that component defines it.
