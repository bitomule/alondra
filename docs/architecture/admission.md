<!-- implements: command-runs -->
# Admission of agents

The gate (`crates/engine-admission/src/admission.rs`) decides when a waiting task's node starts or a
paused one comes back. It measures the system's available memory and swap, and the memory of
Alondra's nodes. Other programs affect the system totals; the daemon does not classify them.

After a restart, starts and resumes wait for valid budgets of memory and the system disk. Memory
needs a positive total and available bytes no greater than that total; zero available bytes hold admission.
A percentage, pressure level or swap counter cannot stand in for those budgets. A first healthy measurement is enough, without a fixed delay at startup. Optional percentage,
pressure and swap readings need not be present.

Invalid readings retain the last valid budgets and cannot establish recovery or include newer node
footprints in an older memory budget. Disk readings require a positive total and free plus purgeable
space no greater than that total. Alondra watches only the Mac's own disk, its system and data
volume: no other volume holds a start or a turn, opens an incident or is remembered. Fast sandboxes bypass memory explicitly for their fake nodes; their
slot and spacing checks still apply.

Independent pressure, low free percentages and swap activity can tighten admission even when the
byte budget is missing. Such readings cannot clear a restriction or count toward swap recovery.
Unknown, incoherent or reset swap counters retain a known swapping floor until a fresh minute of
valid counters establishes recovery.

The disk retains its last valid space budget and recovery margin when a probe fails. Reservations
against it remain after work ends, until a valid space reading accounts for their writes. Every
successful admission records its estimated writes, including work that finishes between samples.
Repeated queries of one admission add no charge. A new admission cannot erase earlier writes or
reuse older consumption credit, even for the same task. Forecasts exclude the task at the front of
the queue and turns held for disk; earlier grants remain counted. The gate reads what the nodes
reserve and decides under one lock, so a sample cannot clear the work it counts halfway.

The disk incident moves only with new samples: the watch looks again on every change of the domain,
and a second look at a sample already taken neither counts toward recovery nor starts it over.

A launch also reads, once, the space of the folder its task's worktree goes in, which may be a
worktree folder the user set on another volume: a folder low on space refuses that launch, and the
refusal gives the unused admission back. That volume is never watched afterwards.
Waiting for a first reading does not invent a measured shortage or an additional recovery margin.

| Check | Holds when | Source |
| --- | --- | --- |
| Slots | active nodes reach the limit | `max_working_nodes`: a number is the most that may work; `auto` is the memory over 4 GiB divided by the measured cost of a node, up to two per core |
| Memory | macOS reports critical pressure, available memory cannot cover the floor and pending nodes, or active swap grows | `MacState::room` |
| Spacing | the last start was under a minute ago (3 minutes under macOS's warning) | `Tuning::spacing` |
| Disk | the disk has no room for the node's build on top of what the nodes at work may still take | `disk_peaks`, `swap_disk` |

The CPU load is shown and recorded in the machine samples, and holds nothing: running tools spend the
CPU, and each tool limits its own work.

Nodes paused or waiting reserve no disk: only the nodes at work, the admissions since the last
disk reading and the next node do. When nothing but the next node reserves a disk, it needs only
that disk's line (5 GB, plus the 2 GB recovery margin once the disk was short), whatever its
estimate, so one node can always work while the disk stays over its line. The floor that holds the
next turns of all but the lightest node and the disk card remain the backstop if it fills the disk.
A node the floor held comes back through the queue once its turn ends, or as soon as the disk has
room when no host of the daemon runs that turn any more: a host that died in the middle of it
leaves the task reading as working with nothing to end the turn. Its resume takes the session over,
or puts the card to try again or cancel the task when that fails.

## What counts as an active node

`max_working_nodes` limits active nodes. The gate, the Tasks list and the header share one count:

| Counts | Does not count |
| --- | --- |
| A turn runs, or its node starts or restarts | Waiting for the user: a question, a permission or the review of its delivery |
| Its own work runs in the background, or commands it handed Alondra (`run_command`), however many | Paused, or stopped by a usage limit, memory, the disk or its provider |
| It owns a slot and Alondra does something for it: CI, validation, the merge, a build, a message or an answer on its way, closing it | Waiting for another task |
| | Waiting for its first slot |

A task owns the slot it got (`Task::slot_since`) until it ends or waits for another task. Only
`DomainState::settle_slots` says so, at the end of every command, and it is stored with the task, so a
restart or an update takes no slot away. A task stored before slots had an owner gets one when it works.
What the task keeps beside that (`Task::slot`) is its host, and the turn it waits for with the time it
started waiting. A task that waits for a turn and owns no slot is in the queue (`Task::queued`). The end
of a host is recorded in one step, and a start of Alondra records in one step the hosts that are gone;
neither takes a slot away.
Whether it uses its slot or lends it is never stored: `DomainState::takes_slot` reads it from the
situation every screen reads, so the gate and the lists count the same.

- **Lending.** A task that waits for the user, or that nobody can move, does not count, so another one
  enters.
- **Going on.** Once the user answers, or what stopped it ends, it goes on in that same look, ahead of
  every other task and over the limit if it must (`carries_its_slot`). If it needs a new process it waits
  only for memory and the disk.
- **Giving it back.** While more tasks work than the limit, the ones among them that got their slot
  after the first `limit` give it back at their next pause: the turn ended and none of their commands
  runs (`DomainState::slots_to_return`). A task that lends its slot is not counted among those first ones,
  so the one that came back keeps its slot and the last to enter gives it back. It does not matter how the turn ended, and
  nothing that runs is cut. They then queue like any task without a slot. If the lender still waits, or
  ended, nobody gives anything back.

So more tasks than the limit work only after a task came back to its own slot, or after the limit was
lowered. A command of a task that holds no slot does not start (`Runs::reconcile` asks
`Admission::may_run_commands`): the task waits for its turn in the same queue as resumes, as a started
task, ahead of new starts of the same priority, and the command starts once the gate gives the slot.
Specs: `task-flow.kept-slot`, `task-flow.slot`, `command-runs.slot`.

A node in the background keeps its process and its memory, and it wakes without passing the gate,
so it keeps its slot. A delivered node whose leftover work still runs waits for the user and lends
it.

A node that waits for an external queue, such as the build queue, counts. It is a live process
running a command, and the daemon has no typed fact that tells that command from any other work. With
8 as the limit, 8 nodes waiting for builds fill it, and the memory stays for the builds they wait
for. Work in the background that hangs holds its slot until its node closes.

## Turns pass the gate

Whatever brings a node back to work ends in one place: its owner hands an input to the provider, or
the answer to a decision its open turn holds (`Driver::step_at`). Before that, the owner asks
`Admission::may_take_turn`. This covers an answer, a message, a handback of a pull request, the end of a wait
for a task, a machine, a usage limit or a server, a wake after an empty turn, and any retry. A new
host covers it too: adoption, a replacement, a move of account or provider, because a host opens its
session on its first input.

What does not fit stays as the task's pending input, with no card and no slot, and the task reads
«Waiting for capacity» with its place in the queue. The queue comes from the domain's state
(`DomainState::waits_for_turn`), not from who asked: an input or an answer waits there whether or not
its owner is looking, and asking only lets it go on in the same look when its task owns a slot or there
is room. The gate gives a slot to a task without one when one frees, by priority and then age, in the same queue as starts and
resumes, and wakes the owner; a task with no owner in this daemon is taken over. The slot counts from
then until what waited reaches the node; something that waits after it queues again. The age lives
in the task (`Task::slot`), stored with it, so a restart of the daemon keeps its place.

A turn of a live host only needs a slot. Neither memory nor the spacing of starts holds it: its process exists or
costs little to resume, and the user's answers do not go out one a minute. The first start of the
queue, when it is ahead of a turn, keeps a slot if only the spacing holds it. A start memory or the
disk holds keeps none, so what cannot use a slot never holds back what can.

Checking and reserving happen under the gate's lock on a state read under it. A start the gate let
through holds its slot until its node exists, however long its launch takes, and gives it back as
soon as its launch ends without one; from then on the node counts by its own state. A resume the
gate let through carries its slot over to the turn it starts.

A queued task the user pauses is a fact of the domain (`Task::paused_in_queue`): its launch keeps
its row in the queue and its age, nothing starts it until the user resumes it, and ending the task
ends the pause. A pause an older daemon kept in `admission.json` is handed to the domain once.

These go on without asking:

- An input to a running turn, which already holds its slot.
- The orchestrator, which the limit never counted.
- A task that is closing: cleaning up frees what the others wait for.
- Controls other than an answer, such as interrupting or stopping a node.
- A turn Claude starts by itself, as when a subagent ends. It counts as soon as it is seen, and
  nothing else enters while the count is over the limit.
- Turns already running when a daemon adopts their hosts, or when the limit goes down. A working
  node is never cut, so the queue waits for the count to fall.
- A `claude --bg` node left paused by an older daemon that the user writes to: the message is
  accepted only while the node moves to the Agent SDK, and reaches it once the move is done.

Available bytes must cover the 20% memory floor, the next node's estimated cost, and the unobserved
part of nodes admitted in the last three minutes. A recent node footprint taken before the system
sample replaces that part of its reserve; it is never subtracted again from available memory.
Duplicate references to one node receive one credit, bounded by its estimated cost. Stale or failed
footprint measurements leave the pending reserve in place.

The memory gate watches a minute of swap activity independently of the disk budget. At least
64 MiB of swap use, allocation growth while swap is in use, or swap-outs together with growth holds
new admissions even with plenty of disk space. Positive changes count separately, so a swapfile
shrinking cannot hide subsequent growth. Recovery needs a full minute of fresh samples without
growth and below the swap-out threshold. Missing allocation readings cannot release an existing
hold. A missing available-memory reading likewise cannot age a low byte budget out of its history.

Memory holds open no card and do not interrupt active nodes. Admission and recovery logs include
system and node memory, pending reserves, swap use and allocation, growth, and the disk budget.
The existing store retention also logs its allocated bytes before and after space recovery.

## A resting node holds no process

A node that rests for two minutes with nothing in its host loses its host and its native process and
keeps its session (`crates/engine-sdk/src/idle_release.rs`). The decision reads the task's
lifecycle alone: no turn, own work, continuation, callback, effect, input or work owed after a merge,
no pause, no move of account or provider, and no plan mode, which a resumed session would open
without.

Whatever gives the task something to do resumes the session natively. A host comes back only while
a node slot is free, and its first turn passes the gate like any other (`may_take_turn`): with every
slot taken, the node waits for capacity, with no card, no host and no slot of its own.

The prompt cache lives on the provider's servers, so closing the process costs none of it. Measured
on 44 138 Claude requests, a session resumed within the hour read 98-99 % of its context from the
cache, and past the hour the cache is gone whether the process lived or not. The wait only spares the
1 to 4 seconds of a resume to a node answered at once.

A native question or plan the node waits on lives in its process, so that node stays open. A child
process the provider never reported as work ends with the host.
