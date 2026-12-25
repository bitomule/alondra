# The map of the specs in the iPhone and Mac apps

How the iPhone and Mac apps draw the specs of a task in a project whose specs Probata reads. The
specs under `specs/spec-map-apps/` are the source of truth; where this page disagrees with one, the
spec wins.

## Cards about specs in the apps
<!-- section: spec-map-apps.cards-overview explains: spec-map-apps.cards, spec-map-apps.captures -->

A card about a task's specs (a plan, a final delivery, a change to approved specs) opens in the
apps on its own text, with the specs folded below it: the summary line the daemon wrote, one row
per component it touches and one per spec that changes, each with its mark and word and, in a
delivery, its state. A row opens the map on that node, and the tab "Specs" opens it on its summary.
The detail of a task opens the same map.

The apps only announce that they draw this map to a daemon that offers it. They never announce the
map of the previous engine, so its projects keep the cards and the editor they had, and a card of a
project without specs looks as it always did.

## Moving through the map
<!-- section: spec-map-apps.map-overview explains: spec-map-apps.map, spec-map-apps.boundary, boundary:spec-map-apps -->

On the iPhone each level of the map (summary, component, spec, scenario) is a screen pushed over
the one before, with the system's back gesture. On the Mac the tree of the map is in the sidebar
and the selected node in the detail beside it; the arrow keys move through the tree and the keys
the daemon gives each action run it. Both draw exactly what the daemon put in each node: a changed
scenario as before and now, its tables, diagrams and mockups, the decisions as prose, each changed
file as text and, in a delivery, the state of each scenario with its tests and files. Nothing is
edited from the map.

Moving through the map asks the daemon only for the images of its mockups. When a new version of
the map arrives the reader stays on the same node, or on the nearest one above it that is left.

## Requesting changes
<!-- section: spec-map-apps.change-requests-overview explains: spec-map-apps.change-requests -->

While a plan or a final delivery waits, the reader asks the agent for a change on any node of the
map or on any passage of the card's text. The requests pile up in a bar at the bottom of the card,
which opens a list to review them, edit or remove one, and send them all at once after a question.
Approving, or taking a delivery as good, with requests unsent asks whether to send them or drop
them. Alondra keeps them until they are sent, so they show the same on the other device and in the
terminal.
