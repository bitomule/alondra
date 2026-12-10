# Fewer turns for the same work

Every turn of a node re-reads its whole conversation, so what work costs follows the number of turns, not the size of the context. These pieces cut turns without capping context.

## Handing a long command to Alondra
<!-- section: command-runs.run-and-wake-overview explains: command-runs.run-and-wake, command-runs.boundary, decision:alondra-runs-what-a-node-waits-for -->

A node that needs a build or a test suite calls run_command with up to 4 commands and ends its turn. Alondra runs them in the task's worktree and wakes the node once, when the last one ends, with each exit code, how long it ran, the end of its output and where the whole output is. The task shows what is running meanwhile. A pause of the node does not stop the commands; cancelling or closing the task does, and a restart of Alondra cuts them and tells the node to run them again.

## What the work spends
<!-- section: metrics-report.token-spend-overview explains: metrics-report.token-spend -->

The report's Summary shows tokens per merged task, turns per validation round, the median turns per session and how many sessions went over 300 turns. They are compared against the merged tasks of the 7 days before these changes, once 25 merged tasks have used them.
