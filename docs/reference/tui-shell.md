# The terminal's frame

What every screen of the TUI shares. The specs under `specs/tui-shell/` are the source of truth;
where this page disagrees with one, the spec wins.

## What the frame may reach
<!-- section: tui-shell.boundary-overview explains: tui-shell.boundary, boundary:tui-shell -->

The frame owns the TUI's state, its keys, the Inbox with its detail pane, the reader and the
drawing of a view's sections. It hosts the screens of other components (cards, specs, images,
commands, settings, gauges), so it depends on each of them and none depends on it: a change to any
hosted screen runs the frame's suite again.

## Cards with tabs
<!-- section: tui-shell.tabs-overview explains: tui-shell.tabs -->

When the daemon sends a card with tabs, Enter opens it on its first tab and Tab moves between
them, Shift+Tab backwards, keeping what was selected in each. A card without tabs opens in the
reader as it always did. The card's buttons and the changes the user asks for belong to the card,
so approving, asking for changes and sending them work the same from every tab. Esc returns to the
Inbox with the card still selected.
