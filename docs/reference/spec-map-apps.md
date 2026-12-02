# The map of the specs in the iPhone and Mac apps

How the iPhone and Mac apps draw and edit the specs of a task. The specs under
`specs/spec-map-apps/` are the source of truth; where this page disagrees with one, the spec wins.

## Cards about specs in the apps
<!-- section: spec-map-apps.cards-overview explains: spec-map-apps.cards, spec-map-apps.captures -->

A card about a task's specs (a plan, a final delivery, a change to approved specs) opens in the
apps on its own text, with the specs folded below it: the summary line the daemon wrote, one row
per component it touches and one per spec it changes, each with its mark and word. A row opens the
map on that node, and the tab "Specs" opens it on its summary. The app only announces that it
draws the map to a daemon that offers it, so an older daemon keeps sending the sheets it sent
before, and a card of a project without specs looks as it always did.

## Moving through the map
<!-- section: spec-map-apps.map-overview explains: spec-map-apps.map, spec-map-apps.boundary, boundary:spec-map-apps -->

On the iPhone each level of the map (summary, component, spec, scenario) is a screen pushed over
the one before, with the system's back gesture. On the Mac the tree of the map is in the sidebar
and the selected node in the detail beside it; the arrow keys move through the tree and the keys
the daemon gives each action run it. Both draw exactly what the daemon put in each node, and
moving through the map never asks the daemon for anything. When a new version of the map arrives
the reader stays on the same node, or on its parent if the node is gone.

## Editing in place and requesting changes
<!-- section: spec-map-apps.editing-overview explains: spec-map-apps.editing, spec-map-apps.change-requests -->

While the plan waits, "Edit" opens the node's editor where the node is, with the path from its
component to it and the explanation of its spec above the form. Steps are edited one per row in
their lanes. A save shows at once and the daemon confirms it; a refused save reopens the editor
with the reason. From any node that allows it the reader can also ask the agent for a change in
their own words: the requests pile up in a bar at the bottom of the map, which opens a list to
review them and send them all at once. Alondra keeps them until they are sent, so they show the
same on the other device and in the terminal.
