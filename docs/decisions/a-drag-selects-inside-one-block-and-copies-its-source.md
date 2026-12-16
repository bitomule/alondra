+++
id = "a-drag-selects-inside-one-block-and-copies-its-source"
title = "In the TUI a drag selects inside one block and copies the text as written"
status = "proposed"
date = "2026-12-16"
supersedes = []
superseded_by = ""
+++

## Context

Selecting with the terminal's own mouse selection took the borders, the gutter and the panel next to the text, and cut paths and links wherever the wrap broke them, so a copied path was broken.

## Decision

The TUI captures the mouse. A drag selects only inside the block or panel where it starts and releasing copies its source text, never the wrap breaks or the frame, with OSC 52 and pbcopy locally. A double click selects a word, path or link, a triple click the block. The wheel keeps scrolling. Option or Shift with a drag keeps the terminal's own selection. The keys y, Y and L stay as an extra.

## Consequences

Copying works over ssh. A drag never crosses into the panel beside it. A terminal without OSC 52 copies only where pbcopy exists.

## Confirmation

The tests of tui-copy.selection drag, click and press the copy keys in the reader and in the detail.
