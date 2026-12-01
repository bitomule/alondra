# Images in the TUI

How the TUI shows the images of cards: drawn in terminals that can, a line that opens them in those that cannot.

## What image drawing may reach
<!-- section: tui-images.boundary-overview explains: tui-images.boundary -->

The piece that draws images reads stored files through the daemon's file route and asks the terminal what it can draw. It depends on no other component with specs.

## Images drawn where they are written
<!-- section: tui-images.inline-overview explains: tui-images.inline, decision:one-image-path-in-the-tui -->

An image a card's text points at with a file Alondra stores is drawn in its place, in the Inbox's detail pane and in the reader, in Kitty, Ghostty and iTerm2. The TUI finds out at start which protocol the terminal speaks, with no setting; inside tmux it lets the images through on its own. An image takes its own size in cells, keeping its proportions: smaller when the pane is narrower, and never more than 20 rows. While it downloads its place says so; if it cannot be fetched its place says why. An image the scroll cuts is not half drawn: its place says to scroll.

## Screenshot tables as grids
<!-- section: tui-images.grid-overview explains: tui-images.grid -->

A table whose cells after the first column are all images or empty, such as light and dark by language, is drawn as a grid: the header as captions over the columns, the first column as the label of each row, the images side by side fitted to their columns. A table with any text in those cells stays a text table.

## Without a graphics protocol
<!-- section: tui-images.without-graphics-overview explains: tui-images.without-graphics -->

In a terminal that cannot draw images, each image is one line with its name, the word Image and the key that opens it: o opens the card from the Inbox, and v in the reader opens it in the Mac's image viewer. A screenshots table stays a table, and selecting it in the reader numbers its images so a number key opens each one. Nothing is approximated in coloured blocks.

## Fetching and keeping images
<!-- section: tui-images.keeping-overview explains: tui-images.keeping -->

Only the images of the card on screen are fetched, each once while it is kept, even when it appears twice. A big screenshot is kept no larger than the TUI can draw it, and at most 32 images are kept: the one shown longest ago gives way and is fetched again if it comes back.
