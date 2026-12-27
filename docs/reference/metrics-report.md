# The metrics report

The words of the Metrics screen and of `alondra metrics`.

## What the metrics report may reach
<!-- section: metrics-report.boundary-overview explains: metrics-report.boundary -->

The report only puts figures into words: it is given the figures and reaches no other component.
The screens of every client and the command use the same words, so changing one changes all.

## How a figure reads
<!-- section: metrics-report.figures-overview explains: metrics-report.figures -->

When a period is compared with another, each figure shows what it was before. A share, such as the
tasks done with no rework, moves in points: from 100 % to 89 % is 11 points down, the difference of
the two numbers on screen. Costs, counts and times keep moving as a percentage of what they were.
Every figure spread over tasks, sessions, PRs or changed lines ends by saying whether it is the
average or the median, because the two are shown side by side and can be far apart. In Spanish a
thousand million tokens and more stay in millions (7300 M, 12.300 M), the unit of the figures next
to them; English writes billions (7.30 B). The JSON of the command does not change.

## Comparing versions of a model
<!-- section: metrics-report.model-versions-overview explains: metrics-report.model-versions -->

Each task counts under the exact version that wrote most of its output, such as «Opus 5.6», even
when it was launched as «opus». A task whose sessions were never measured reads «Opus (versión sin
registrar)». `--model` keeps the report to one version, by its id or its name, or to a whole family
with `--model opus`. `--compare model:claude-opus-5-5` sets another version beside it over the same
period, and `--compare date:2026-12-21` compares both sides of a date. Tasks older than 90 days,
which are kept added up by week, keep their version from the release that brought this.

## What an answer costs
<!-- section: metrics-report.answered-turns-overview explains: metrics-report.answered-turns -->

The metrics report counts the user's answers to tasks, the median wait from an answer to the task's
next turn, and the answers after which the first request wrote more to the prompt cache than it
read: a cold resume, which costs the whole context again.
