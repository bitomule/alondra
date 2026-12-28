# Plain summaries of changes to specs

How a change to specs reaches the user in words they can read. The specs under
`specs/spec-summaries/` are the source of truth; where this page disagrees with one, the spec wins.

## What the author writes
<!-- section: spec-summaries.summary-overview explains: spec-summaries.summary, decision:spec-cards-speak-plainly -->

An author that drafts a change to approved specs, or proposes a lasting decision, sends a summary
with it: a headline of at most 120 characters that says what changes, why in at most 400, one to
six blocks that show it, and an optional technical note of one line. A block is a before and
after (one to eight rows, each a case with what happened before and what happens after), a table
(two to four columns, up to twelve rows), a Mermaid diagram (up to 4000 characters, of a kind every
client draws), an image (a PNG or JPEG of at most 2 MB that Alondra keeps) or a short text (up to
600 characters). The summary is written in the user's language and declares it. A change that
alters no file needs none. Changes stored before summaries existed still read, without one.

## How a result and a plan open
<!-- section: spec-summaries.opening-overview explains: spec-summaries.result, spec-summaries.plan, spec-summaries.guidance, spec-summaries.captures, decision:what-the-user-decides-opens-with-a-summary -->

A final result carries the same summary, and its card opens with it before the detail. Without it
the result goes back to the agent, which hears what is missing. A progress notice and a result
closed without a card need none, and an agent whose tools are older than Alondra still delivers. A
plan opens with a paragraph of what changes, one of why (each of at most 400 characters) and at
least one table, diagram, image or further paragraph, all before its first point; the summary of the
specs that go with a plan opens it instead. Alondra checks that structure and never reads the words.
What was stored before reads as it did.

## How the author sees the change
<!-- section: spec-summaries.spec-view-overview explains: spec-summaries.spec-view -->

The tool `spec_view` returns the spec engine's views of the task's worktree with the author's draft
files laid over them, each behaviour marked new, changed (with what it held before), or removed
against the worktree's commit. A draft the engine cannot read comes back as its problems, by file
and line. A draft of many files is named by its files of the worktree, as in a proposal. The call
writes nothing.

## What the card shows
<!-- section: spec-summaries.card-overview explains: spec-summaries.card -->

The card takes the summary's headline as its title and draws its blocks, then why, then the
technical note in one line, with the buttons to approve or answer. File paths, boundaries and steps
stay out of it; a client that draws the map still finds them in the tab "Specs". A change stored
without a summary shows its reason and the titles of the specs it touches. The cards of a validation
that did not pass name each scenario by its title and the title of its spec.

## What the summaries may reach
<!-- section: spec-summaries.boundary-overview explains: spec-summaries.boundary, boundary:spec-summaries -->

The summaries depend on the spec engine, which reads the views, and the task flow, which keeps the
changes and decisions they belong to.
