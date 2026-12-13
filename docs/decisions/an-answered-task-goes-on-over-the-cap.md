+++
id = "an-answered-task-goes-on-over-the-cap"
title = "A task the user answers goes back to work over the limit of working nodes while its prompt cache lives"
status = "accepted"
date = "2026-12-13"
supersedes = []
superseded_by = ""
+++

## Context

A node that asks the user a blocking question gives up its slot, and the gate starts other work in
it. When the answer arrives, the task waits in the queue like any turn: ahead of new starts of its
own priority, behind new starts of a higher one, and never ahead of a node that works. Most answers
arrive within minutes, but most answered tasks then waited for a slot for far longer than the user
took to answer, and some waited past the lifetime of their prompt cache. A Claude session on a
subscription keeps its conversation in the prompt cache for one hour after its last request.
Resumed within that hour, the first request reads the context from the cache; after it, the whole
context is written again. Alondra already records when each task's last request was and how long
its cache lasts.

Three ways were weighed: keep the slot empty and reserved while the user answers; admit other work
and let an answer take the slot of a start that has not begun; or let an answered task go on over
the limit. Keeping the slot leaves capacity idle for every question. Taking a pending start's slot
does nothing when every slot is held by working nodes, which is the usual case.

## Decision

A task waiting for the user holds no slot. When the user answers it (a question, a permission held
inside a turn, a plan) and its last request to the model is less than one hour old at the moment
the answer arrives, the gate gives it its turn at once, even when every slot is busy. At most one
task works over the limit at a time. It counts as a working node: while it works over the limit,
nothing new starts until the working nodes are back under the limit. Memory and disk hold it as they
hold one more node, and it never stops a node that works.

An answered task whose cache is gone, whose last request is unknown, or that finds the place over the
limit taken waits for a slot ahead of every task that has never started, whatever their priority.
Among answered tasks, priority goes first and then the oldest answer.

The decision is taken when the answer arrives, when a slot frees, when a node ends and when the
daemon starts, comparing the answer's time with the last request's: no timer decides.

## Consequences

An answered task usually works again within seconds and reads its context from the cache, so a
question no longer costs a rewrite of the whole context. For a while one node more than the limit
may work, which the memory and disk gates still bound. A task that waits for the user longer than
an hour loses its right to go over the limit, but still goes back before any new start. The number
of answers, the median wait and the cold resumes after an answer are shown in the metrics report,
so the effect is measured.

## Confirmation

The scenarios of `disk-gate.answered-turn` drive the gate with a virtual clock: an answer within
the hour goes over the limit, a second one waits, an expired or unknown cache waits first in the
queue, new starts of higher priority wait behind answered tasks, memory and disk hold the extra
place, and a restart or a repeated answer keeps one turn. The scenarios of
`metrics-report.answered-turns` show the wait and the cold resumes.
