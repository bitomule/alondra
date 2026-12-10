# The screens of a task's specs

Where the user reads and edits the specs of a task. The specs under `specs/task-specs-screen/`
are the source of truth; where this page disagrees with one, the spec wins.

## The map of a task's specs
<!-- section: task-specs-screen.map-overview explains: task-specs-screen.map, decision:specs-open-as-one-map, decision:a-task-keeps-the-components-its-specs-touch -->

The specs of a task are one map, built by the daemon and drawn the same way by every client. It
starts with a summary: the stage (plan waiting for approval, approved, delivered) and the level,
how many components, specs and scenarios change and how, one line per component with what it owns
and how many of its specs change, and a diagram of the components and what each depends on. Below
come the components, each with its boundary (what it owns, regenerates and depends on, its stored
data and its suites) and every spec it has: the ones the task changes with their scenarios, the
others by title and number of scenarios. Then the decisions and the reference prose the task
proposes, the prose read as text.

Every node says how it changed against what the project had, with a mark and a word: + new,
~ changed, − removed, · unchanged. A changed scenario marks the steps it removes and adds. Once a
delivery is validated, each spec and component counts its scenarios by state, the ones not
validated first, and each scenario says its state as the delivery card does once its spec is
opened (see the next section).

The map is drawn from what Alondra kept with the task: the changed files and, for each component
they touch, its boundary and its other specs as they were when proposed. A task proposed before
Alondra kept them says that the boundary was not kept. A client that does not announce the
capability `spec_map` keeps getting the screens it got before.

## A delivery's map brings its scenarios when a spec is opened
<!-- section: task-specs-screen.delivered-specs-overview explains: task-specs-screen.map -->

A delivery can hold hundreds of scenarios, each with its checks, tests and judgments, so its map
does not carry them. The map of a delivery has one node per spec, with the title, the mark, the
state and how many scenarios are in each state, and a link to the view that opens that spec. The
view `delivery_spec:<delivery card>:<spec>` is the one that already opens a spec for clients that do
not draw the map; for a client that announces `spec_map` it also holds the node of the spec with
a line for each scenario and one node per scenario, with the same identifiers they would have had in
the whole map. A client adds those nodes to the map it holds and draws them as it draws any other.
The maps of a plan, of approved specs and of a change are small enough to hold every node.

## Cards that open on their specs
<!-- section: task-specs-screen.from-cards-overview explains: task-specs-screen.from-cards -->

A card about a task's specs holds their map as its first tab. A plan card has the tabs Specs and
Plan; a final delivery Specs and Result; a change to approved specs Specs and Change, its map
marked against what is approved. The card's buttons belong to the card, so approving or asking for
changes works from either tab. In a project without specs, or for a plan whose level is none, the
card holds no tab and opens as it always did, with nothing about specs it did not hold before.

## Editing from the map
<!-- section: task-specs-screen.editing-overview explains: task-specs-screen.editing -->

While the plan waits, the specs are edited from the map itself. Each node offers what it allows,
with a key: e edits it (a spec or a scenario, or one of its diagrams and mockups, chosen from a
short menu when there is more than one), a adds inside it, x takes it out of the plan after
asking, and N changes the level from the summary. The forms are the editor's; the separate list of
what to edit is gone. Once the plan is approved, no node of the map can be edited.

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
network, and they declare the spec engine as the only component with specs they depend on.
