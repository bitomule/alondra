+++
id = "q-goes-back-and-quits-only-from-the-lists"
title = "In the TUI q goes back, and quits only from the Inbox or Tasks"
status = "accepted"
date = "2026-11-29"
supersedes = []
superseded_by = ""
+++

## Context

In a document q went back, while on Metrics, Settings, the scheduled work and the allowed rules it closed the whole TUI. The same key either closed a screen or the program, depending on the screen.

## Decision

q does what Esc does wherever something is on top of the Inbox or Tasks, and leaves the TUI only from those two lists. The command :q does the same. Ctrl-c, :quit and :qa leave from any screen. A new screen on top of the lists takes q as a way back, never as a way out.

## Consequences

One press of q too many never throws the user out of the TUI from an inner screen. Leaving from deep inside takes more than one q, or Ctrl-c, or :quit. No confirmation is asked before leaving.

## Confirmation

The tests of tui-quit.keys press q and run :q on each screen.
