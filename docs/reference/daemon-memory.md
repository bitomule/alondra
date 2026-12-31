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

## The spec maps of open tasks
<!-- section: daemon-memory.spec-maps-overview explains: daemon-memory.spec-maps -->

An open task keeps the map of the specs it proposed, had approved and delivered. The domain holds
each map as its JSON text and parses it only when a card is drawn: parsed into values it took about
four times the memory of the text. What is saved on disk did not change.

## What a command costs
<!-- section: daemon-memory.command-cost-overview explains: daemon-memory.command-cost, decision:ended-tasks-live-on-disk -->

A command used to copy the whole domain before applying, so its cost grew with every task ever
run. Now a command allocates in proportion to what it changes: the same answer costs the same on
a HOME of 100 tasks and on one of 2,300 with the same inbox, and no copy of the domain stays after
the command ends. The inbox is still worked out again whole on each command, so its cost grows
with the cards that wait in it.

Its time grew with the domain as well: each commit compared every task field by field (above all
the 40 KB validation rounds), checked every invariant over the whole domain, ran rules that walk
every card, and rebuilt the read index and the inbox. Telling a node took about 1 ms on 100 tasks
and between 19 and 41 ms on 2,300. Now each copy of the domain remembers what the command wrote,
so comparing, checking and updating the views reads only that. Whether the running nodes are
paused is found by looking through the tasks once for all of them, where each running node used to
cost a look through every task.

Most tasks ended long ago, and a command no longer reads them. The domain keeps which tasks are
still open, or ended with something left to settle, and which requests are open; a command reads
those and the ones it writes. A domain that cannot tell what changed since then reads every task,
so the list only saves work and never decides what is true. Saving a task no longer counts its
history or looks up its waiting messages again, as long as nothing else wrote to the store since
the last command; when something did, both are checked as before. What still grows with the domain
is the inbox: the read index lists every card that waits in it again on each command.

Telling a node is held in bytes allocated, which a busy Mac does not change: on the realistic HOME
a TellNode may allocate at most 1.25 KB more per extra task of the domain than on a HOME of 100
tasks (today just under 1 KB). A walk that allocates nothing would not show in that count, so the
tasks looked at to find the task of a node are counted too: at most 10 looks per task of the
domain, however many nodes run.

Asking and answering a question is still held in time. On the realistic HOME it costs at most three
times what it costs on a HOME of 100 tasks (today about twice). Making the small HOME cheaper
raises the ratio even when the realistic HOME gets no slower, so a change that removes a fixed cost
from every command may need the limit measured again.

The time check measures processor time, not elapsed time, in rounds that alternate between the
small and the realistic HOME, and compares the median of the rounds: a busy Mac slows both HOMEs of
a round alike, so the ratio holds under load. Two more checks keep the shortcut honest: after each
of 300 mixed commands on the realistic HOME, the check of every invariant over the whole domain
still accepts what the command left, and the inbox and read index equal a rebuild from scratch.
A change that breaks an invariant is still refused with the same message.

## What an ended task keeps in memory
<!-- section: daemon-memory.ended-journals-overview explains: daemon-memory.ended-journals, decision:ended-tasks-live-on-disk -->

When a task is done or cancelled, its journal of events leaves memory and stays on disk; the task
keeps its final state. Reopening it reads the journal again, so it goes on exactly where it was,
also after a restart. A runaway task that wrote 110,000 events costs memory only while it runs.

## What else an ended task leaves on disk
<!-- section: daemon-memory.ended-details-overview explains: daemon-memory.ended-details, decision:ended-tasks-live-on-disk, decision:ended-task-cards-keep-their-text -->

An ended task keeps in memory a summary: its title, state, dates, pull requests and whatever the
read index shows of it. A card of it that still waits in the inbox, such as a notice nobody read
or one of Alondra's problem cards, stays in memory until it is read or the task is archived. Its
other cards, its validation, its specs and its stages stay on disk. Opening the task, its specs or
one of its cards reads them from disk for that screen only. A command that names one of them
reads them for that command only, and a reopening reads them back for as long as the task is open
again. A task that continues an ended one, or depends on it, reads its validation and final
result from disk. The cards of an ended task keep their whole text: nothing cuts them once the
task ends.

## The ceiling
<!-- section: daemon-memory.budget-overview explains: daemon-memory.budget -->

On the realistic HOME the domain keeps at most 64 MB allocated once opened, with its read index.
Seven simulated days in which 300 tasks start, work, deliver and end add at most 4 MB to that:
memory follows the work in progress, not the history.

## When the whole domain is read from disk
<!-- section: daemon-memory.whole-reads-overview explains: daemon-memory.whole-reads -->

The daemon keeps the domain in memory and compares two counters of SQLite before each use: one
that another connection's commit moves, and one that its own writes move. When either moved, it
reads the whole domain again, which holds a second copy of it while the first one is still in use.

Two kinds of write move its own counter and leave the domain as it was, so the daemon leaves them
out of the comparison: notes it stores beside the domain (what a checkout held at the last look, a
queued start, the API failures of a node) and changes it undid. Only what those writes added is
left out. The few writers that change the domain's own tables outside a command drop the copy in
memory themselves, so their change is read whatever is written after it.

Reading the domain takes the stages, specs and validation only of tasks that have not ended, and
checks the journal of an ended task without keeping its records. On the realistic HOME the opening
holds at most 96 MB at once.

## What the whole daemon takes
<!-- section: daemon-memory.hourly-line-overview explains: daemon-memory.hourly-line -->

The tests measure the domain on an invented HOME. A daemon in use also holds the live data of the
nodes, and memory it already freed that macOS still charges it. Its log gives those numbers when it
starts and every hour, against a ceiling of 512 MB for the whole process:

```text
daemon memory: 240 MB, within its ceiling of 512 MB (150 MB in use, peak 700 MB); whole domain read from disk 1 time since the last line
```

The first number is the one Activity Monitor shows. A large gap between it and the bytes in use is
freed memory that was not given back, left by a peak. Many whole reads in an hour mean something
writes to the domain's database without the daemon leaving it out. Being over the ceiling only
changes the line: nothing stops and no card is sent.

## What serving the screens keeps
<!-- section: daemon-memory.served-screens-overview explains: daemon-memory.served-screens -->

A screen is drawn from a whole copy of the live data: every node with what it does, the pull
requests and the times of the inbox. On a copy of a real HOME with 2,732 tasks one of those copies
weighed about 17 MB, nearly all of it the nodes. The daemon keeps the live data of the last 64
combinations of screens so that an unchanged screen is answered at once, and it used to keep the
whole copy with each: a phone asking for its screens while the domain changed added 1.1 GB in 28
rounds. Now it keeps only the parts, which those combinations share, and the whole copy belongs to
the request that draws with it and is freed when that request ends. The same 28 rounds add 56 MB,
and the memory levels off at about 65 MB from the 70th round on.

The check counts allocated bytes, not time, in a process of its own: with 1,000 nodes, 24 rounds
of the loop after the first may add at most 8 MB (today about 4.8 MB, 39 MB with the whole copies
kept).

## How long saved tool outputs stay
<!-- section: daemon-memory.context-retention-overview explains: daemon-memory.context-retention -->

The output of each tool a node runs is saved as the context a reopened or continued task starts
from. Seven days after a task was last done or cancelled, the retention pass deletes its saved
outputs and the store gives their space back to the disk. A running task, also a reopened one,
keeps all of its own.

## How an ended task's journal is summarized
<!-- section: daemon-memory.history-summary-overview explains: daemon-memory.history-summary, decision:ended-journals-are-summarized -->

Thirty days after a task was last done or cancelled, the retention pass replaces its journal of
lifecycle events with a summary: where its lifecycle ended, the revision it reached, and the few
records read again later (the nodes and executions it ran on, the questions it kept, the doubts it
resent, the last failure its crash report explains). Its history of states and their times, its
metrics and its lasting record live elsewhere and stay as they were. Reopening a summarized task
starts from the summary and goes on with the next revision; when it ends again, its summary is
renewed 30 days later. The store refuses to delete any event no summary covers, and the space the
events took is given back to the disk.
