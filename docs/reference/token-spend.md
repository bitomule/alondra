# Fewer turns for the same work

Every turn of a node re-reads its whole conversation, so what work costs follows the number of turns, not the size of the context. These pieces cut turns without capping context.

## What the work spends
<!-- section: metrics-report.token-spend-overview explains: metrics-report.token-spend -->

The report's Summary shows tokens per merged task, turns per validation round, the median turns per session and how many sessions went over 300 turns. They are compared against the merged tasks of the 7 days before these changes, once 25 merged tasks have used them.
