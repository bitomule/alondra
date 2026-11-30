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
