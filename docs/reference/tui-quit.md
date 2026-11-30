# Leaving a screen of the TUI

What q and the quit commands do.

## What the way out may reach
<!-- section: tui-quit.boundary-overview explains: tui-quit.boundary -->

The rule decides from what the TUI has on screen and reaches no other component with specs.

## What q does
<!-- section: tui-quit.keys-overview explains: tui-quit.keys, decision:q-goes-back-and-quits-only-from-the-lists -->

q goes back one step wherever there is something on top of the Inbox or Tasks: a screen, a
document, a menu, a confirmation or the focused detail. From those two lists it leaves the TUI.
The command :q does the same, while Ctrl-c, :quit and :qa leave from anywhere. While you write in
a text box, q is a letter. The help names what q does on the screen behind it.
