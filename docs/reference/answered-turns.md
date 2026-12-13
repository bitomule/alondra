# Answered tasks and slots

How a task that asked the user goes back to work.

## When an answered task works again
<!-- section: disk-gate.answered-turn-overview explains: disk-gate.answered-turn, decision:an-answered-task-goes-on-over-the-cap -->

A task that asks the user a question gives up its slot while it waits, so the user's slowness never
holds a slot. When the user answers, the task goes back to work at once if its last request to the
model is less than an hour old: that is how long Claude keeps a subscription session's prompt cache,
and resuming within it reads the context instead of writing it again. It goes even when every slot
is busy, but only one task at a time may work over the limit, nothing new starts while it does, and
memory and disk hold it as they hold any extra node. A task answered later, or that finds the place
over the limit taken, waits for the next slot ahead of every task that has never started.

## What an answer costs
<!-- section: metrics-report.answered-turns-overview explains: metrics-report.answered-turns -->

The metrics report counts the user's answers to tasks, the median wait from an answer to the task's
next turn, and the answers after which the first request wrote more to the prompt cache than it
read: a cold resume, which costs the whole context again.
