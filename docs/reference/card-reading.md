# Reading a card

How a Done, Problem or Permission card is laid out, and how Alondra keeps it that way. Cards about
spec changes, decisions, plan approvals, results and questions have their own pages.

## One order, each thing once
<!-- section: card-reading.check-overview explains: card-reading.check, decision:card-detail-order -->

Every card you open reads top to bottom in the same order, on the TUI, iPhone and Mac:

1. **Header**: the kind (Done, Problem, Permission) in its colour, who sends it, the Mac and when.
2. **Title**: what happened or what is asked, whole. It never names the task: that is the next line.
3. **Subject**: the whole title of the task or request and its project. Opening it opens the task.
4. **Message**: one paragraph. What happened, why, and what changes for you.
5. **What is decided**: the command, the list of tasks, the diff, once.
6. **Options**: a label that says what will be done, and below it what happens after you choose it.
7. **Technical detail**: the raw error or output, last.
8. **History**.

A problem is red, a permission plum and a done card green, on every client. No line says only the
kind again («Resolve the problem»), no section repeats the task, and the options are never
written a second time in the body. A Problem card about a task whose session could not be resumed
reads:

```
! PROBLEM · Alondra · studio-mac · 2 min ago
The task stopped and Alondra could not resume it
Weekly release · alondra
Its session was cut and could not be opened again. Until you choose, the task does not move.

  1  Try again
     Alondra opens its session again where it left off.
  2  Cancel the task
     The task ends and stops working.
```

A check reads the words Alondra writes on every card and names the card and the rule it breaks:
four or more words repeated in two parts, a title or subject that ends cut, an option without a
description of its own, a line that reads the same on every card of its kind. What a node writes
in its own result is its own and is not read for repeats. The failures known today are listed,
and the list only shrinks.

## A plan card
<!-- section: card-reading.plan-overview explains: card-reading.plan-face, card-reading.plan-detail, card-reading.whole-lists, decision:card-reading/a-plan-card-tells-one-story -->

The closed card says what changes and why, whole, and how many things the agent chose without
asking. With specs that is the headline and why of their summary; without them, the two paragraphs
the plan opens with. A plan a result proposes keeps the result's own sentence first. The points of
the plan are only in the opened card.

Opened, it reads once from top to bottom: what changes, what the agent chose without asking (the
list of the plan's first `> [!IMPORTANT]` callout), what will be done, and, folded, the sections
after the last point of the checklist. Alondra reads the structure of the plan, never its words.
No card counts what it leaves out: every name is listed.

## A test card
<!-- section: card-reading.test-overview explains: card-reading.test-card, decision:card-reading/a-test-card-is-read-step-by-step -->

A card that asks to try something is followed with the phone in the other hand. The agent sends why
the test is needed, where, the steps as a list, and what each answer means, and Alondra writes the
card from them: the closed one says the why and how many steps there are; the opened one reads
where, the numbered steps and what to answer, under headings in the user's language. Both are
answered with Works or Doesn't work. A part that is missing or too long goes back to the agent,
never cut. A test sent before the parts existed is shown as it was sent.

## The gallery
<!-- section: card-reading.gallery-overview explains: card-reading.gallery -->

Alondra builds one catalog with every Done, Problem and Permission card it can show, and the cards
of a node that stopped, in English and Spanish, about a task with the longest title a task can
have. The gallery draws that catalog in the TUI, on iPhone and on Mac, in light and dark, so any
change to a card shows before and after on every client.
