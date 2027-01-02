# What a node writes

A node chooses the text, links, images and files of its cards. Alondra shows them as content and
leaves every action to the user.

## In the terminal
<!-- section: node-content.terminal-overview explains: node-content.terminal -->

`alondra status`, the command line's messages and the TUI print a node's text without control
characters, so it never clears the screen, moves the cursor or adds a line that looks like
Alondra's own. `o` on a file opens it with the Mac's app only when its type is just viewed: an
image, a PDF, text, audio or video. Any other file is selected in the Finder without opening it,
and its line says so. Quick Look previews any file.

## In the iPhone and Mac apps
<!-- section: node-content.apps-overview explains: node-content.apps -->

Links of a card's text open only the web and mail; any other link is plain text. Images on GitHub
and the copies Alondra stores load by themselves. An image on another server shows a box with its
name and server and loads when the user presses it, because loading it tells that server who
opened the card and when.

An image in a table is drawn in its cell. When an image cannot be loaded, its place shows its name
and why: the Mac did not answer, with Retry; the Mac no longer holds the file; or its server did not
give it.
