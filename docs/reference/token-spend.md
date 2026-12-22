# Fewer turns for the same work

Every turn of a node re-reads its whole conversation, so what work costs follows the number of turns, not the size of the context. These pieces cut turns without capping context.

## Handing a long command to Alondra
<!-- section: command-runs.run-and-wake-overview explains: command-runs.run-and-wake, command-runs.boundary, decision:alondra-runs-what-a-node-waits-for -->

A node that needs a build or a test suite calls run_command with up to 4 commands and ends its turn. Alondra runs them in the task's worktree and wakes the node once, when the last one ends, with each exit code, how long it ran, the end of its output and where the whole output is. The task shows what is running meanwhile. A pause of the node does not stop the commands; cancelling or closing the task does, and a restart of Alondra cuts them and tells the node to run them again.

## Recording a spec's validations together
<!-- section: node-calls.validation-batch-overview explains: node-calls.validation-batch, decision:a-batch-of-validations-is-recorded-whole -->

A validator judges every scenario of a spec or suite and then records all the results in one call of record_validation, with a list `results` of up to 100 items. Alondra checks the whole list before storing anything: if one item is wrong, nothing is stored and the refusal names every wrong item, so the validator fixes them and sends the list again. The commit is read once for the list. The old single form still works.

## A new session for every round
<!-- section: stage-handover.fresh-session-overview explains: stage-handover.fresh-session, decision:a-new-session-per-round -->

An implementer or validator never carries its conversation into another round. Work sent back, changes asked on the pull request, conflicts, a failed merge, a validator's commit that moved, and delivered work that comes back to a task without stages all start a new session from the handover packet. Answers, finished waits and command outcomes inside a round reach the session that is working.

## What the work spends
<!-- section: metrics-report.token-spend-overview explains: metrics-report.token-spend -->

The report's Summary shows tokens per merged task, turns per validation round, the median turns per session and how many sessions went over 300 turns. They are compared against the merged tasks of the 7 days before these changes, once 25 merged tasks have used them.
