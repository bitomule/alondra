# The protocol of views

What the daemon sends and every client draws. The specs under `specs/view-protocol/` are the
source of truth; where this page disagrees with one, the spec wins.

## Data every client draws
<!-- section: view-protocol.boundary-overview explains: view-protocol.boundary, boundary:view-protocol, decision:shared-frames-are-components -->

A view is a title, tabs, sections and items, and the actions each allows with their keys. A
client names the capabilities it draws in each request, and the daemon sends an item only to a
client that announced it can draw it, so an older app keeps drawing what it knew. The protocol is
data and its encoding: it reaches no disk, network, program or thread, and depends on no other
component with specs than the spec engine. Screens that need something new from it add their scenarios here instead of
claiming its files.
