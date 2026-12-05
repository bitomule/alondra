# The daemon's memory

How much memory `alondrad` keeps, what it keeps, and how it is checked. The specs under
`specs/daemon-memory/` are the source of truth; where this page disagrees with one, the spec wins.

## Measuring it on a copy of a HOME
<!-- section: daemon-memory.measure-overview explains: daemon-memory.measure, boundary:daemon-memory -->

`alondrad --measure-memory <home>` copies the domain database of a stopped HOME into private
scratch storage, opens the domain on that copy exactly as a start would, and prints the bytes it
keeps allocated, in total and by part: tasks, cards, validations, journals and the read index. It
starts no node, listener or worker and changes nothing in the HOME, so it runs on a copy of a real
HOME while the real daemon keeps working. The memory checks build their own HOME with the shape of
a real one: 2,300 tasks, 60 running, 396,000 journal events with 110,000 in one runaway task,
8,000 cards, validations and saved tool outputs in the proportions measured on a live HOME.

## What a command costs
<!-- section: daemon-memory.command-cost-overview explains: daemon-memory.command-cost, decision:ended-tasks-live-on-disk -->

A command used to copy the whole domain before applying, so its cost grew with every task ever
run. Now a command allocates in proportion to what it changes: the same answer costs the same on
a HOME of 100 tasks and on one of 2,300, and no copy of the domain stays after the command ends.

## What an ended task keeps in memory
<!-- section: daemon-memory.ended-journals-overview explains: daemon-memory.ended-journals, decision:ended-tasks-live-on-disk -->

When a task is done or cancelled, its journal of events leaves memory and stays on disk; the task
keeps its final state. Reopening it reads the journal again, so it goes on exactly where it was,
also after a restart. A runaway task that wrote 110,000 events costs memory only while it runs.

## How long saved tool outputs stay
<!-- section: daemon-memory.context-retention-overview explains: daemon-memory.context-retention -->

The output of each tool a node runs is saved as the context a reopened or continued task starts
from. Seven days after a task was last done or cancelled, the retention pass deletes its saved
outputs and the store gives their space back to the disk. A running task, also a reopened one,
keeps all of its own.
