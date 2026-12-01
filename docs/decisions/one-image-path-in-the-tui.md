+++
id = "one-image-path-in-the-tui"
title = "The TUI fetches, keeps and draws every image through one piece"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

The TUI drew images in two places of its own: an attachment opened in the reader and the preview of a file attached to a new request. Images written in a card's Markdown showed only their name, and the spec sheets will need to draw their mockups too. Each place had its own fetching, sizing and drawing, so each new place would add another.

## Decision

One piece of the TUI owns images: it fetches a stored file once, decodes it away from the drawing, keeps it shrunk to the largest size the TUI can draw, sizes it in cells from the terminal's font, and draws it, whole, in the rows the text reserved for it, or says why it cannot. Card Markdown images, attachments in the reader and spec-sheet mockups all go through it. The terminal's graphics protocol is the one ratatui-image detects at start, including inside tmux; with none, every image is a line that opens it, never an approximation in coloured blocks.

## Consequences

A new place that shows an image only reserves rows for it and names its route. Memory stays bounded at 32 kept images, each no larger than it can be drawn. A terminal without graphics shows no picture at all, only lines that open each image in the Mac's viewer. Images on the Inbox's list rows are out of this piece's scope: the list stays text.

## Confirmation

The tests of `tui-images.inline`, `tui-images.grid`, `tui-images.without-graphics` and `tui-images.keeping`, and the captures of `tui-images.inline/inside-tmux` from a Ghostty window.
