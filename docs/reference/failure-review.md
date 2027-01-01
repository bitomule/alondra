# The review of repeated failures

A scheduled task that reads what kept going wrong in one project and proposes better instructions for
its agents. The specs under `specs/failure-review/` are the source of truth; where this page disagrees
with one, the spec wins.

## Where it is turned on
<!-- section: failure-review.form-overview explains: failure-review.form -->

Schedules offers the review in the terminal, the iPhone and the Mac, with or without schedules.
Choosing it opens a new schedule already filled in: weekly on Monday at 09:00, active, with every
pull request reviewed by you even where the project merges by itself. It needs a project. Saved, it
is one more schedule.

## Where a review starts
<!-- section: failure-review.window-overview explains: failure-review.window, decision:the-runs-say-where-a-review-starts -->

The agent of a scheduled task that lists setbacks without a date gets those since the run of the same
schedule and project before its own, up to when its own started. A run that never started or whose
task was cancelled is left out, so its cases are read again. Without an earlier run it covers the last
30 days. Alondra works this out from the runs it already keeps and stores no mark.

The first page also names the last 20 earlier reviews, newest first: their task, date, state (`done`,
`cancelled` or `open`), pull requests and, once ended, the reference of their delivery.

## What the agent does
<!-- section: failure-review.guide-overview explains: failure-review.guide -->

It reads the guide `failure-review` (`read_skill`, for every provider). A failure counts when two
different tasks have it with the same cause. The review corrects or removes a rule before adding one,
proposes at most 5, changes only the instructions for agents, and puts them all in one pull request.
With nothing to propose it ends in silence.
