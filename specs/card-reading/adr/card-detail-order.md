+++
title = "The detail of a Done, Problem or Permission card says each thing once, in one order and one look"
component = "card-reading"
+++

## Context

The Done, Problem and Permission cards read worse than ever in the TUI, on iPhone and on Mac. A
real card about a task whose session could not be resumed showed a title cut at the task's name,
a generic line («Resolve the problem»), its message, the kind header in the middle of the body,
the same message again in other words, its options as flat lines with no difference between
label and description, and a context row repeating the cut task title. The daemon builds one
view per card and the three clients draw it, so most of the repetition comes from the daemon, and
each client orders and colours it its own way: a problem is gold on iPhone and Mac and red in the
TUI, and a permission is the same red as a problem on iPhone and Mac.

## Decision

Every Done, Problem and Permission card detail, and the cards of a node that stopped, follow one
order, and each part says something no other part says:

1. Header: the family's mark and kind in its colour, then dimmed who sends it (Alondra or the
   node), the Mac and when. Always first.
2. Title: what happened or what is asked, whole, never cut, without the task's name. The largest
   text of the card.
3. Subject: the whole title of the task or request, and its project, smaller and secondary. It
   opens the task.
4. Message: one paragraph that says what happened, why, and what changes for the user, in the
   normal reading colour.
5. What is decided: the command, the list, the diff, when there is one; shown once.
6. Options: each a label that names what will be done, emphasised, and below it, apart and
   secondary, what happens after choosing it.
7. Technical detail: the raw error or output, last, small and folded where the client can fold.
8. History.

There is no generic line per kind («Resolve the problem», «Allow this action», «Choose an
option»): the header and the options say it. There is no context row repeating the task. The
daemon never cuts a task or request title in a detail; the lists cut by width.

Each family has one colour on every client, used only on its header and main button: Problem
red, Permission plum, Done green; a stopped node keeps the orange (yellow in the TUI) of a
decision. Each colour meets contrast AA on the card's background in light and dark.

Cards about spec changes, decisions, plan approvals, results and questions keep their own specs
and their own words; the clients draw them in the same frame (header first, options with label
and description) without changing what those specs ask.

## Consequences

The daemon stops writing the generic line, the context row and the copy of the options in the
body, and rewords every card of the three families. The TUI moves its header above the title;
iPhone and Mac show the origin and the Mac in the header, change the colours of Problem,
Permission and Done, and show the command of a permission once. Old cards stored with a cut title
keep it; new ones are whole. A change to the shared frame retakes the captures of the spec cards
and keeps them meeting their specs.

## Confirmation

The check of card-reading.check reads every card of the catalog of card-reading.gallery in both
languages, with a list of known failures that only shrinks, and the gallery shows each card in
the three clients.
