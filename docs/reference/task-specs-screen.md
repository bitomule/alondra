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
counts them, the ones not validated first. The map of a waiting plan holds the author's summary at
the top and opens on it; any other opens on the first thing that changes, or on a
delivery on the first scenario not validated.

The map is drawn from what Alondra kept with the task: the changed files, for each component they
touch its boundary and its other specs, and the other components, as they were when proposed. A
task proposed before Alondra kept them says that the boundary was not kept, and has no rest of the
project. A client that does not announce the capability `spec_map` keeps getting the screens it got
before.

## Very large changes
<!-- section: task-specs-screen.large-maps-overview explains: task-specs-screen.large-maps, task-specs-screen.probata-map, decision:specs-are-edited-as-sheets -->

In a project Probata reads, a changed file shows the lines that change with three lines around them,
and a new or removed one is shown whole. A screen holds at most 744 KB. When the map of a change
takes more than 700 KB, the scenarios and decisions that are unchanged or only moved show their
title and where they were, without their steps or their text, and a scenario that moved together
with its spec leaves where it was to the spec. The components with what they depend on and ask of
each other are drawn once, in the summary. What changes is always shown in full. In such a map
the iPhone and the Mac offer "Request a change" on the summary, on the components of the change and
on what changes; in the terminal it can be asked for on any element. The
terminal also edits any of them: the map holds the actions to edit once, and the row of keys shows
the ones the selected element admits. A change that does not fit even so is refused when the agent
proposes it, and it proposes it in parts; an edit of yours that does not fit is refused when
applied, and its preview lists its files instead of a map.

## The diagrams of a Probata map
<!-- section: task-specs-screen.diagrams-overview explains: task-specs-screen.diagrams -->

In a project Probata reads, the map draws what the change touches from what Probata said when the
specs were read. Nothing in a diagram is worked out by Alondra or written by an agent, and each one
says "Generated from the specs" under it.

- **Summary**: the components the change touches, the ones linked to them and what each asks of
  the other. In a final delivery it also holds the coverage: how many scenarios of each component
  passed, are out of date, failed, are not verified or are checked by hand.
  Last comes "What has to be validated again": the tests, the specs to review against their
  scenarios and the judgments of an agent or a person whose record the change makes old. Only the
  kinds with something to do have a box. A change that reopens nothing says so in a line, and a
  warning takes its place when Probata could not read the project.
- **Component**: the tree of its specs. A scenario that changes has its own box with its mark; the
  ones that do not change share one box with their number.
- **State machine**: a node of its own under its component, with its states and events. Its new,
  changed and removed events are counted apart from the scenarios, in the component and in the
  line at the top. In a delivery each event says its state. A state machine the change removes is
  still there whole, with every event removed.

Probata does not say whether a boundary or a state changed, so they have no mark; that change is
read in the files of the map.

The terminal folds long texts to fit a diagram in the pane. One that still does not fit is read as
a list with a line for each box and each arrow, under a line that says so. A task keeps what its
diagrams need when its specs are read; the map of a task stored before shows only the diagrams it
has data for. The diagrams a spec cites are drawn as before, with no such line.

The summary an agent writes says so where it is shown, on the card of a change of specs or of a
decision: "The agent's explanation, not taken from the specs".

## Cards about specs
<!-- section: task-specs-screen.from-cards-overview explains: task-specs-screen.from-cards -->

A card about a task's specs holds no map. A plan card opens with the author's summary and shows,
after the plan, one line with the counts of the map; with the buttons of the card, one to the specs: "Edit the specs" where they are
edited by hand, "See the specs" in a project Probata reads. The card of a change to approved specs
and of a lasting decision show their summary and "See the specs", and a final delivery offers it
under its rows per spec; in the terminal, f lists it first, above each spec. A waiting card also says
how many requested changes are unsent and sends them. In a project without specs, or for a plan whose level is none, there is no button. While an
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
<!-- section: task-specs-screen.edits-on-the-map-overview explains: task-specs-screen.edits-on-the-map, decision:specs-are-edited-as-sheets -->

In a project Probata reads, the map is edited from the plan until the task ends, by a client that
announces `spec_editor` (the terminal; the iPhone and Mac apps do not edit yet). What a node offers
follows the file it comes from:

| Key | Command | Where |
|---|---|---|
| e | Open its sheet, or its file as text when it has none | a component, spec, scenario, decision or file |
| a | Add the smallest new piece and open its sheet | the components group, a component, a spec |
| R | Rename it and its references in the specs | a component, spec, scenario, or a decision the task adds |
| R | Replace with a new decision that supersedes it | a decision the project already had |
| x | Take it out, after asking | a component, spec, scenario, or a decision the task adds |

Every command writes into one edit of the task that Alondra keeps apart from its specs until the
user applies or discards it. The preview (v from a card or the map that says an edit waits) is a
map of what the edit changes, with the diff of each file, or one line per error, named by its
scenario, that opens the editor there. It applies with p, after saying what applying will do, and discards with X. When the
edit cannot be applied yet, the button is disabled and says why.

## The sheet of an element
<!-- section: task-specs-screen.spec-sheet-overview explains: task-specs-screen.spec-sheet, task-specs-screen.state-sheet, decision:specs-are-edited-as-sheets -->

In the terminal, e on a spec, a scenario, a decision or a state machine turns the panel where it is
read into its sheet, so that writing a spec asks for no syntax: the title, what it is about, when,
then, the cases, how it is checked and the decisions it rests on, each in its own field, with lists
where there is a choice. In a narrow terminal the sheet takes the whole panel. A state machine is a
table of from, what happens and to, with its drawing beside it.

The sheet keeps nothing of its own: it is read from the text of the file and each change rewrites
only the lines of what changed (`crates/spec-sheet`, a library without screen, disk or network,
which the daemon shares). What it does not write, such as diagrams and other tags, is listed under
"Also has" and stays. A title written over an element renames it, with everything in the specs that
cites it. Adding a scenario starts by choosing what is to be described, and a new sheet left without
writing leaves nothing.

A problem is said beside its field in plain words with a way to put it right, and Ctrl+N goes to the
next one. One that Alondra has no words for is said as Probata says it. Component and project
settings, files written with the keywords of another language, state machines that do not exist yet
and files that cannot be read open as text, saying why.

| Keys | What they do |
|---|---|
| Arrows, Home, End, PgUp, PgDn | Move |
| Tab, Shift+Tab | Next or previous field |
| Enter | New line or row, open a list or take a way out |
| Backspace, Del | Delete; on an empty line, take it out |
| Alt+Up, Alt+Down | Move the line |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+N | Next thing to put right |
| Space | In a list of several, mark it |
| F2 | The text of the file, and back |
| Ctrl+P | Save and see the preview |
| Esc | Close a list, else save and see the change on the map |
| Ctrl+C | Save and quit |
| F1 | These keys |

## The terminal editor of spec files
<!-- section: task-specs-screen.spec-editor-overview explains: task-specs-screen.spec-editor, decision:specs-are-edited-as-sheets -->

The text of a file is the advanced view, one key (F2) away from its sheet. It shows one spec file with line numbers and colours, and under it the problem of the
cursor's line or the explanation of the name there. It checks, completes and explains with the
Probata library the terminal links, over the whole project with the user's text laid over it, in a
thread of its own: writing never waits and sends nothing to Alondra. Completion and explanations
exist for `.feature` files; `.toml` files and decisions get colours and problems. A file over
128 KiB is only read. Diagrams and mockups are not edited here.

Probata writes only in English and takes no language, so Alondra holds the Spanish of each of its
sentences (`crates/spec-help/src/words.rs`), which the editor, the preview and the refusal
to apply share. Names, titles, steps and the words of the language, such as `then`, stay as they
are. A problem without its Spanish shows its code, never the English sentence. Moving to another
Probata means reading its sentences again: a test fails until `SENTENCES_OF` names that version.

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
| F2 | Back to the sheet it was opened from |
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
