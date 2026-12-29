# Read side: how screens read the domain

The rules at the end are also in `docs/agents/code.md`.

## The shape in one paragraph

The domain changes only by committing a command. Each commit builds, once, a **read index**
(`ReadIndex`, `crates/domain-model/src/read_index.rs`) from the new state and publishes state and
index together as a `ReadSnapshot`. Every screen, the changes feed, the badge, the push gate and
push content read that snapshot plus a **live snapshot** (what nodes, hooks, GitHub and the machine
report, `crates/daemon-server/src/views/live.rs`). Nothing on the read side copies the domain, runs a
command to see what it would do, or walks every task or card for each row it draws.

```
command ──▶ DomainState::execute ──▶ SQLite commit ──▶ ReadSnapshot::build(state)
                                                        │  state + ReadIndex, same revision
                                                        ▼
            DomainRuntime::read() ──▶ views::build(key, RenderContext { domain, index, live, … })
                                  ├─▶ changes feed (versions per open view)
                                  └─▶ inbox_badge / waiting_cards / push_gate / push content
```

## The committed snapshot

- `DomainRuntime` (`crates/daemon-server/src/domain_runtime.rs`) keeps `snapshot: RwLock<Arc<ReadSnapshot>>`.
  `publish` replaces it after a commit while the store is still held; a replayed command that
  hands back the state already published builds nothing.
- `DomainRuntime::read()` hands out the `Arc` without the store, a transaction or a copy.
- `ReadSnapshot::pair` refuses an index built from another revision or epoch (`stale_revision`):
  a screen never mixes data from two revisions.
- The index is a client read model, never authority: commands, guards and the SQL transaction
  decide; the Agent SDK host does not read it.

## Built on the revision before

A command costs what it changes, not how many tasks the domain has ever had, so the index of a
revision is built on the one before it (`ReadIndex::build_after`, which `ReadSnapshot::build_after`
calls with the previous snapshot). The state keeps its tasks, cards, requests and agents in
`PersistentMap`s whose copies share their entries, so comparing two revisions
(`PersistentMap::changes_from`) allocates only for the entries that differ.

- The groupings by id (the cards of a task, a node or a PR, the tasks of a request, a node, a
  dependency or a reviewer, the PRs of a task, the members of a group of questions) are persistent
  maps too. A change regroups only the keys it touched (`Touched::regroup`), always the same way a
  build from nothing does.
- The reading of an ended task is shared with the previous index while the task, its cards, its
  PRs, its lifecycle and what holds it back are as they were (`Builder::kept`), and so is the
  reading of a node whose agent and tasks all are (`Builder::node_kept`). Open work is read again
  each time: it is what changes.
- The rules, the slots and the counts do not walk the ended tasks. The state keeps which tasks are
  open, or ended with something left to settle, and which requests are open (`OpenWork`), and a
  command reads those and what it wrote. A state that cannot tell what changed since reads every
  task. Every command run in a test checks that what it kept is what a look at every task finds.
- What the schedule says of tasks and nodes is one shared value, replaced only when the schedule is.

`assert_index_matches` also builds the index on the one it checked last and requires it to equal
the one built from nothing, so every test that checks an index checks the incremental build too.

## What the index holds

Relations, by id:

| Accessor | What |
|---|---|
| `tasks_of_request` | the tasks of each request |
| `task_of_node`, `node(..).tasks`, `node(..).all_tasks` | the task a node works for (its latest open one, else its latest), its non-archived tasks, every task it had |
| `cards_of_task`, `cards_of_node`, `cards_of_pr`, `cards_of_document_revision` | the cards of each task, node, PR and document revision |
| `blocked_by`, `blocks` | what holds each delivery back (the open cards in front of it), and which deliveries each open card holds back |
| `task(..).open_blockers`, `task(..).open_dependencies` | the open tasks that hold a task back, and those it still waits for |
| `reviewers`, `dependents`, `prs_of_task` | the tasks that review a task, those that depend on it, the PRs it registered |
| `group_members`, `group_complete` | questions asked together |
| `scheduled`, `failed_launch`, `schedule_title` | tasks created by a scheduled run, the error of a failed launch, the schedule that launched a node |
| `mcp_waiting`, `mcp_waiting_for`, `mcp_wait_of_task` | the open tasks that wait for an MCP server, oldest card first, by server and by task |
| `accounts` | the provider accounts in the user's order, each with its state, email and plan, as the daemon last recorded them (`RecordAccounts`) |
| `account_usage`, `margins(now, today)`, `usage(now, today)` | what each account last said of its usage windows (`RecordAccountUsage`, from the SDK's `rate_limit_event` and the probe), and from it, at the reader's clock, each account's margin, the combined margin and the usage gauges |

What is derived from the domain alone:

- `TaskReading`: attention, activity, the instruction it was handed back with, a failed merge, its
  cards waiting for the user (including snoozed cards), whether it waits for the user or only
  for a review of its delivery.
- `NodeReading`: phase, whether it merges an authorized PR, its waiting cards, the work it said it
  still does after its PR merged.
- `acting`: the card the user can act on for each task.
- `asks_outside_tasks`: the orchestrator asks the user something that belongs to no task.

The inbox, ordered and decided:

- `queue` (every inbox card in order, with `queue_position`), `waiting` (Waiting for You, each card
  with its buttons), `waiting_card`, `counts` (roots, pending, unread information outside archived
  tasks).
- `snoozed` lists open snoozed cards with their persisted Unix-millisecond return times;
  `snoozed_card` looks one up by id and `next_snoozed_until` gives the earliest time.
  `assert_index_matches` checks both the visible queue and the snoozed list against the state.
  Screens do not compare these times with a clock.
- Snoozing hides only a card from `waiting` and its badge. The task's attention, lifecycle and
  `waits_for_user` still include it. Task screens resolve both visible and snoozed cards from the
  index, retaining the question summary and access to the card. `SnoozeCard` requires an open
  visible card and a future time; `UnsnoozeCard` returns it immediately; the system's
  `ResurfaceDueCards` takes an explicit time.
  Returning persists `resurfaced_at_revision`, puts the card before ordinary inbox entries and
  requests `NotifyUser` even though the task's attention did not change. Existing dependencies
  still come before cards they hold back. A new agent card in the same task wakes snoozed cards;
  replacements retire the old card and inherit its return position. Answering, accepting or
  retiring a snoozed card clears its return time.
- `item` returns a card outside Waiting for You with its buttons, decided from the index by the
  same rules; `task_actions` gives a task's cancel, reopen and archive buttons.

What the index does **not** hold: text in the client's language and live data (what a node is
doing right now, a pause the machine imposed, PR checks). The view adds those from the
`LiveSnapshot`.

The on-demand rules the index is built from and checked against (`DomainState::inbox_orders`,
`item`, `attention`, `delivery_blocked_by`, `task_actions`…) still live in
`crates/domain-model/src/projection.rs`. The name is historical: `DomainProjection`,
`projection()` and `inbox_projection()` were removed.

## Buttons: pure guards

`DomainState::guard(actor, envelope)` (`crates/domain-model/src/guards.rs`) judges a command on
`&self`, without copying or changing the state: the envelope checks (protocol, epoch, id, fence,
expected revision), then the command's own rules. `apply` calls the same guard before it changes
anything, so a button and its command share one set of rules. Guards read what holds a delivery
back through the `Holds` trait, which the index implements, so a button is decided without
scanning the cards.

Commands with a guard today: accept delivery, decide a proposed plan, submit feedback, authorize
merge, cancel, reopen and archive a task. Any other command is judged only when it runs.

## Views, feed and notifications

- `views::build(key, RenderContext)` (`crates/views/src/lib.rs`) dispatches by `Family`:
  Home, Card, Document, PullRequest, Sidebar, Tasks, Task, Request, Orchestrator, Schedules,
  Schedule, NewRequest, IssuePicker, Search, Machine, McpServers, Accounts. `RenderContext` carries `domain`, `index` and
  `live`.
- The daemon's view cache (`crates/daemon-server/src/views/cache.rs`) keeps rendered bodies (256) and
  versions per input — view, client, language, transport, revision and live data (4096). A client
  that already holds a version is answered "unchanged" from there without mounting the view.
- The changes feed compares versions; only views never mounted with those inputs are mounted.
- `home` (iPhone) and `sidebar` (Mac) embed the first three cards of Waiting for You
  (`first_cards`), so the first card arrives with the first answer.
- The badge, card retraction, the push gate, push content and the Mac's notices read the
  committed snapshot; push content is built once per language, not per phone.

## Live data

`live::gather` reads what no command records. Snapshots are kept until a fact they were read from
changes: the domain revision and any row written to the store, hooks, node reports, the usage
pause, the fleet gate, PR details, and the live sampler's clock. Facts are observed before reading
and checked again on every lookup, so a snapshot read across a change is never served. The part
every key shares is kept once per language; keys that read files or GitHub (`machine`,
`new_request`, `issue_picker`) read their own part every time.

## How it is held in place

| Check | Where | Fails when |
|---|---|---|
| Index equals the state's on-demand answers | `assert_index_matches`, after every command of arbitrary histories (`read_index_tests.rs`) and of the core tests (`tests.rs`, `card_tests.rs`) | the index disagrees on queue order, Waiting for You and its buttons, counts, acting cards, blockers, relations, items, reviewers, dependents, PRs, task buttons, schedule marks |
| Guard equals execution, every button | `assert_guard_matches_execution`, in `action()` under `cfg(test)` | a button's guard accepts or refuses differently from running its command on a copy |
| Guard equals execution, every refusal | `guards_refuse_what_the_commands_refuse` (`domain/tests.rs`) | any button command × 5 actors × 5 envelopes × 4 delivery states disagrees |
| View budget | `//crates/views:views_budget_test` | a key renders cold over 750M CPU instructions (median of 5) on a real-size domain, or a `Family` has no measured key |
| Index cost | `bazelisk run -c opt //crates/core:read_index_cost -- --check-cost` | building the index of a real-size domain with 420 waiting cards takes over 10 ms |
| Snapshot pairing | `domain_runtime.rs` tests | a commit publishes a state without its index, or a stale pair is accepted |
| Live snapshot reuse | `views::live` cache tests | a fact change does not force exactly one new read, or a snapshot read across a change is kept |
| Action budget | `//crates/views:views_budget_test` `every_action_of_the_user_fits_its_budget_on_a_live_size_domain` | reading, answering, accepting, requesting changes, messaging, prioritizing, cancelling or reopening costs over 1,000M CPU instructions (median of 5; about 620M today) on a domain of ~1,400 tasks and ~8,600 cards: the command on one copy of the state, the read index after it and letting the old state go |
| Owner transactions read no whole domain | `an_observation_and_its_commands_never_read_the_whole_domain` (`wiring/owner_tests.rs`) | a command staged after an SDK observation reloads the domain from SQLite instead of building on the transaction's draft; under `test-hooks` every staged command also checks its draft equals a reload |
| Side writes keep the cached state | `what_is_written_beside_the_domain_never_has_it_read_again`, `a_change_that_is_undone_never_has_the_domain_read_again` (`store-sqlite/src/tests.rs`) | a row that is not domain state (a queued launch, a notice of specs, a provider's failures), or a transaction that was undone, has the next command read the whole domain again under the writer lock |
| Ended tasks do not multiply card reads | `ended_tasks_do_not_multiply_the_cards_a_command_reads` (`transition_cost_tests.rs`) | sixteen times the ended tasks make a command read more than twice the cards |
| A live gather is linear | `a_live_gather_looks_at_each_task_once_however_many_nodes_there_are` (`views/live.rs`) | four times the nodes make one gather look at more than four times the tasks (`measure::tasks_read`) |

Both budgets count the instructions the CPU retired (`tests/views_budget_meter.rs`), not time. On
a shared Mac time, CPU time included, grows with the load, because a thread lands on a slower core
or shares caches; the instructions of the same work do not (under `taskpolicy -b`, the efficiency
cores, the test took 2.5 times as long and no action or large view moved over 3%). macOS counts
them for the whole process, so the target runs its tests one at a time; outside macOS the budgets
are not enforced. They catch more work, such as a walk of the domain per row; they do not catch the
same work missing the cache more often.

`make views-measure DB=<copy>` measures each step on a copy of the real domain
(`sqlite3 -readonly ~/.alondra/domain.db ".backup /path/copy.db"`); it never opens the live file.

## Measurements

Starting point, copy of the real domain on 15 October (alondrad 0.2.81, ~300 tasks, ~280 nodes,
~1730 cards):

| | time |
|---|---|
| `GET /views/home` uncached | 2.9–5.5 s (16.4 s seen on the Mac) |
| one card | 2.2–2.8 s (1.5–9.1 s seen on the Mac) |
| domain projection, per view | 1.2–2.7 s |
| `live::gather`, per request | 150–215 ms |

What each phase changed, as measured:

| Phase | Measured |
|---|---|
| 1. Pure guards | inbox projection 1631.6 → 7.4 ms; cold views 1.2–2.1 s → 150–243 ms |
| Live data once per change | home (iOS) first/repeat 208.7/185.3 → 12.6/0.6 ms; five cards 1540 → 31 ms |
| 2. Read index per revision | index build 0.7 ms on the real copy, 2.2 ms median on the 420-waiting fixture |
| 3. Views read the index | real copy, cold `GET /views` 5.3–13.7 → 0.4–6.1 ms |
| 4. Feed and notifications | badge 5.3 → 0.00 ms, push gate 10.7 → 0.00 ms, push content 5.1 → 0.13 ms per change |
| 5. Home carries first cards | trips to the first card 2 → 1 (172 → 80 ms at 80 ms per relay trip) |
| 6. Projections removed | −1958 lines; index build 2.40 → 2.3 ms |

Now, 16 October, `main` at 08a02484:

Copy of the real domain (351 tasks, 304 nodes, 326 requests, 1817 cards, 257 PRs, 1 waiting),
`make views-measure`:

| | ms |
|---|---|
| `ReadIndex::build` | 1.0 median, 1.4 max |
| Waiting for You, counts and acting cards from the index | 0.000 |
| commit one command, index included | 19.0 |
| `live::gather` (home), first after a change | 7.5 |
| `GET /views/home` iOS, cold / warm | 6.8 / 0.5 |
| `GET /views/home` TUI, cold / warm | 0.6 / 0.4 |
| `GET /views/sidebar` Mac, cold / warm | 2.1 / 0.6 |
| `GET /views/tasks`, `task:…`, cold | 0.6–1.2 |
| six card views, total | 3.6 |

Real-size fixture (`views_budget_test`: 286 tasks, 287 nodes, 1858 cards, 270 PRs, 12 waiting):
index build 1.6 ms; every view 0.04–1.4 ms median against the 50 ms budget (sidebar 1.4, search
1.4, the rest under 0.6). `bazelisk run -c opt //crates/core:read_index_cost -- --check-cost` (308 tasks, 1708 cards, 420 waiting): 2.4 ms
median, 2.7 ms max against 10 ms.

What is left of a cold home on the real copy is the live gather; the commit cost is SQLite.

## What a daemon start reads

A start (and `alondrad --preflight`, which runs the same start on a snapshot of HOME) opens the
domain once (`DomainRuntime::open`, handed to `DomainDaemon::over`) and builds the first snapshot
from:

- the domain tables (`repository::load_rows`);
- the lifecycle journal of every task: `lifecycle_tasks`, `lifecycle_events` replayed in order,
  `lifecycle_inputs` (each input a task holds pending is looked up once, `persistence::KnownInputs`)
  and the relations a replay checks (`lifecycle_cards`, `lifecycle_dependencies`,
  `lifecycle_delivery`, `lifecycle_current_execution`). Each journal is replayed once
  (`alondra_store::read_journal`): the domain's records are read from each event as it is
  applied (`record_for`), and the lifecycle the replay leaves gives the endings and both journal
  validations (`DomainState::load_journal`, `validate_loaded`).

The journal is read in the order SQLite stores it, not task by task: one pass over
`lifecycle_inputs` gives every task's texts and known inputs, and one pass over `lifecycle_events`
feeds each event to its task's replay (`read::in_stored_order`). Tasks that run side by side
interleave their events on the same pages, so walking each task's index fetched every page once
per task. A task whose rows are not stored in revision order, or that fails in that pass, is
replayed again through its index, which reports its failure as before. `store_test`
`the_journal_of_interleaved_tasks_is_read_in_one_pass_over_its_pages` counts SQLite page-cache
misses with a cache far smaller than the journal.

An ordinary open checks the schema and performs restart recovery, but does not run SQLite's
exhaustive `integrity_check` or `foreign_key_check`. Those audits remain on creation and
migrations between stored schema versions. A change or removal of previously existing tables
checks only those tables: `integrity_check` of each table still there, and `foreign_key_check` of
those tables and of every table that references one of them. Opening a 744 MB database from the
previous release, whose only change adds one column, took 40-62 s with the whole-database audit and
takes 10-12 s this way. Adding schema objects without changing existing table formats uses SQLite's
DDL and foreign-key validation; it does not audit unrelated historical pages. Full audits can also be requested with
`alondrad --check-database <path>` on a stopped HOME or a
private HOME copy including its `service-home.lock`. The diagnostic takes that existing lock
exclusively, copies the database and its WAL or journal into private scratch storage, then checks
physical integrity and foreign keys read-only in one transaction. A hot journal is recovered only
on that private copy. SQLite never opens the source, so even its coordination files stay unchanged.
It exits before configuration, domain recovery,
listeners or workers. It does not validate the domain's journal;
ordinary startup and preflight still do that.

Beyond those checks it reads no row of `provider_observations`, `provider_commands`,
`command_audit` or `semantic_receipts`: the SDK owners read their own rows when they adopt an
execution. What a start
costs grows with the journal's events and inputs, and only linearly; `store_test`
`a_replay_looks_up_each_stored_input_once_however_long_it_stays_pending` and `alondrad_test`
`opening_the_domain_replays_a_long_inbox_once_in_linear_memory` hold it. An event costs the
logarithm of the inputs its task holds pending, not their number: the aggregate keeps them in a
persistent queue (`Inputs`, `rpds`), so `apply` copies the state for nothing, and after each event
the replay only looks at the inputs that event names (`Event::inputs`).

The regression `opening_the_domain_does_not_read_historical_observation_pages` adds 500,000
released observation rows to the same synthetic domain and counts SQLite page-cache misses
through open and load. It requires the read work to stay bounded, including when two additive
tables and a view need creating. An explicit audit, restoring a column of an existing table,
and removing a retired table still read the added pages. This checks work rather than elapsed
time or the OS cache.

On a later 343 MB live-HOME snapshot (243,986 observations and 104,870 lifecycle events), an
instrumented startup spent 793 ms in the physical audit and answered in 2,482 ms. The live
preflight spent 3,133 ms copying SQLite and 1,651 ms auditing it; journal replay took 893 ms.
The observation bodies had already been released by normalization: the remaining cold-open
scan came from auditing every stored page, rather than normalizing those observations again.

On 2026-11-03 the live HOME held 393 MB and 180,786 lifecycle events, 110,894 of them from one
task that recorded the end of its host in a loop. Sampled on that HOME, 0.3.15's preflight took
7.2 s, 2.1 s of it opening the domain (0.84 s auditing, 0.91 s replaying the journal, a fifth of
that in scattered page reads); without the audit and with the journal read in stored order it
took 3.3 s, 0.54 s of it opening the domain (0.40 s replaying). On fresh copies of that HOME, with
the Mac's load between 27 and 40, 0.3.15 answered `/daemon` in 6.7–12.3 s and the new start in
0.9–2.9 s. What is left grows with the journal's events: replaying them costs about 3 µs each.

SDK host adoption and the initial legacy-session reconciliation finish before delivery,
scheduling, admission and other producers start. Admission tuning and the configuration of watched volumes finish
before activation too. Recording the release's first start runs on a blocking worker alongside
supervised HTTP; waiting for the database writer does not delay polling the listener.

### How long raw SDK observations keep their bytes

`provider_observations` holds every event an SDK host sends. Its bytes are read only while the
normalizer has not passed them: the commit that moves the checkpoint replaces the bytes of every
observation below it with one byte (`X'00'`) and keeps the digest, which still tells a copy the
host sends again (`Duplicate`) from a different one (`ObservationConflict`). The checkpoint's own
observation and those not normalized yet keep their bytes; the schema's triggers refuse anything
else. Once an execution is no longer its task's current one, its released rows are removed and
only the checkpoint's observation stays. `retention` runs the bounded pass
(`LifecycleTransaction::retain_evidence`) a minute after start and every hour, and gives the disk
the space back with `PRAGMA incremental_vacuum`; each pass holds the domain's writer, so its
queries read only what they may change: the input texts it lets go of are looked for among the
inputs of ended tasks alone, with the uncertain dispatches listed once (a check per input through
its task's dispatches took a minute per pass for a task with tens of thousands of inputs); a database still without incremental vacuum is
rebuilt once with `VACUUM`. Nothing in Alondra shows these bytes; to see what a native Claude
said, read its host's `sdk/<instance>/outbox`.

### How long command bodies and receipts are kept

Every commit writes a `command_audit` row (its revision, time, actor, command id and the command's
kind), the whole command in `command_bodies`, and a `semantic_receipts` row (the command's digest
and outcome, so the same command arriving again returns that outcome instead of running twice).
The audit row stays for as long as the domain: the time of a revision is what task history,
`task_state_times`, message and inbox times and `alondra metrics` read, and `write_mark` reads the
newest revision. The audit row keeps all of an `assign_task`: `launched_by_alondra` reads it for
nodes launched before launches were recorded in `model_decisions`. Nothing reads a body after the
commit. A receipt is read only while the same command can arrive again: app retries are cut before
the domain by one-use ids and an envelope that expires in 120 s, the TUI retries in memory with a
new id per action, the relay queues nothing, and a node retries a card with the same
`interaction_id` right after a failure.

`domain_store/retention.rs` keeps bodies and receipts a week (`WINDOW_MS`) with a list of
per-table policies, each one bounded pass the `retention` loop repeats under the writer lock:
commands older than a week lose their body and their receipt, walking revisions from
`retention_marks`; receipts older than a week go, and those written before receipts carried a time
are dated by the first pass. Bodies live in their own table so that letting them go removes whole
rows: shrinking a row in place leaves its page mostly empty for good. Audit rows written before
that, with the command inside, move their body out once and the store is rebuilt once after. A new
table policy is one more entry in `POLICIES`.

### What an ended task keeps

Once a task is done or cancelled, a card of it shows as settled without its content, its detail
lists only cards that wait, and its history comes from `task_history`. Its cards that no longer
wait, its validation, its specs and its stages leave memory (`DomainState::release_ended_details`,
after each commit and when the domain loads) and stay whole in the store: a card that still waits,
such as a notice nobody read of a task not archived, stays until it is read or the task archived.
`EndedDetails` knows which tasks let go of them and reads them back through `StoredDetails`, its
own read-only connection. A command reads back the details of the tasks it names by id, card, pull
request or node, and of the tasks those continue, depend on, wait for, stack on or implement the
plan of (`related_tasks`), and the commit lets them go again. A screen of an ended task, the start
of a task that builds on one, and the validation a continuing task delivers read them back the same
way, for as long as they are built. The cards of an ended task are no longer cut: the first
4 000 characters of the final result are what a task that builds on it reads (`result_excerpt`),
and the first line of a body is the title the orchestrator reads (`body_title`). Cards cut by
earlier releases keep their `shortened` mark.

The same pass removes the provider commands of executions that are no longer current (their bytes
are read only while their dispatch is claimed, and no claim outlives its execution), lets go of the
text of an ended task's inputs (only the current execution is sent a text; replaying the journal
needs the ids), and empties the text of an ended task's messages once they were handed or given up
(rows, attempts and outbox stay for `alondra delivery list` and the push records). The journal's
triggers allow exactly that; journals from before get the new triggers on open, without rewriting
a table. The first pass marks the store as owed one rebuild, which gives back the pages earlier
releases freed by cutting cards.

Thirty days after a task last ended (`task_history`, as for its saved tool outputs), the `retention`
loop replaces its lifecycle events with one row of `lifecycle_summaries`: the ended lifecycle at the
revision it reached, and the journal records read again after a reopening (admissions, kept
questions, resent doubts, how its work after the merge ended) with the last failure its crash report
explains. A replay starts from that row and applies only the events after it; a journal read back
in memory starts with its `Summarized` record and counts the records it stands for, so revisions
and positions go on as before. `lifecycle_event_retained` deletes an event only under its task's
summary, and a summary is written only for an ended task at its current revision. Each pass takes
whole tasks, oldest end first, until 20 000 events; every 20 000 summarized events owe the store a
rebuild, because rows deleted across the whole table free few pages whole. The history of states
and times, the metrics and the lasting record of a task read other tables and do not change.

22 October, copy of the real HOME (69.1 MB): the first run of the whole retention leaves 36.5 MB,
as compact as its `VACUUM INTO` (`interactions` 12.0 → 3.9 MB, `lifecycle_inputs` 2.0 → 0.4,
`provider_commands` 1.7 → 0.1, `domain_messages` 1.2 → 0.4); a week later, with nothing new
written, 19.8 MB. A batch of 32 tasks holds the writer lock 51 ms.

21 October, copy of the real HOME (64 MB `domain.db`, 4974 journal events; one closing task held
1568 pending inputs, 1563 of them the same closer message): preflight 5.15 s → 0.48 s. Before, each
event looked up every pending input again with a freshly prepared statement (1.2 M lookups per
open, the domain opened twice), 81 % of the time.

Later the same day, the same copy (1916 events in that task): loading the domain took 375 ms →
54 ms (median of 20, test build). Before, each open replayed every journal five times, and every
event copied the task's whole queue of pending inputs.

## What a commit costs, and what kept the daemon busy

November 2026, on a domain of ~1,060 requests, ~1,500 tasks, ~1,070 nodes and ~6,300 cards, the
daemon spent most of its CPU and held its writer lock in three places, found by sampling the
installed daemon:

- Every SDK observation that recorded a fact read the whole domain from SQLite again (40–52 % of
  the active samples): its evidence rows changed the connection's write count, so the cached
  state looked stale. A command staged inside an owner transaction now builds on the
  transaction's draft (`command::Base::Draft`); only a write by another connection reloads.
- A command copied the state twice and dropped two copies; a probe copied it once more. It now
  copies once (`DomainState::transition`) and keeps the published state when nothing changed.
- Retiring the cards of ended tasks looked through every card once per ended task. It is one pass
  over the cards.
- Each live gather found every node's task by walking all the tasks, several times per node, and
  the gate's queue rebuilt its fact index once per task. Both now build `NodeTasks` and the fact
  index once (`DomainState::tasks_waiting_for_turn`).

In December 2026 the same reload was back, by two other ways: a table beside the domain written
without telling the cached state, and a refused transaction, whose undone rows SQLite still counts.
One reload held the writer for 14.6 s of a 15.6 s «Accept». Every write outside a command now says
whether the copy holds (`note_side_write`) or not (`forget_copy`), and each reload leaves a log
line with its reason. An action of a second or more logs what it waited for locks and who had them.

Actions waited behind those reloads for the writer lock: a «Seen» took 49 s and a pause 76 s at
worst. On the synthetic domain of the action budget an action now costs 35–42 ms of CPU: about
6 ms copying the state, 13 ms building the read index and the rest in the command's rules.

## Sharing live snapshot components

The daemon's `views::live::Snapshot` holds each `LiveSnapshot` field in an immutable shared
component. An equal field reuses its previous storage and SHA256 digest. Changing the observation
minute or a keyed field therefore does not serialize or hash the unchanged node collection.
Key variants share the common components. Rendering through `&LiveSnapshot` still materializes
one owned value lazily; rebuilding a gather still walks sources and compares fresh rows.

The internal content digest combines field names and component hashes with explicit lengths and
a domain tag. Every `LiveSnapshot` field must be listed: its exhaustive destructuring fails to
compile when a new field has no component. Serialization keeps the public JSON order and omission
rules. Gauge equality also checks signed zero; nonfinite values keep JSON's null representation.
Feed cursors remain opaque `c1` values, and old whole-JSON hashes are accepted without inventing a
visible change. This digest is for view freshness, not authentication.

Content reuse does not validate the facts behind a gather. Domain, store, report and other source
marks are still checked before and after it, including before cache insertion. Equal content read
across a source change cannot make a stale set of marks current.

During a bounded observation window, `digest_serializations` and `sampler_serializations` count
actual component JSON serializations. Their byte totals and categories count serialized field
values; `*_structural_bytes` stays zero because no whole snapshot is serialized for these hashes.
`component_serializations` is their sum. `hash_operations` and `hash_bytes` include both component
SHA256 computations and the small root manifests. Comparisons count component comparisons and outer
collection rows actually examined (including short-circuiting), not nested field comparisons.
`materializations` and `materialized_node_rows` expose full values copied for rendering. These
counters describe remaining work as well as work avoided; they are not a claim of incremental
source gathering or a CPU budget result.

## Identifying changed node inputs

The committed index also holds `LiveNodeReading`: the domain inputs used by a live node row,
including its name, all task IDs, launch request selection, SDK state and wait-file identity.
It preserves the node machine's task selection; `task_of_node` has a different selection rule.
Publication compares these readings once and retains changed IDs, including removals, in an
immutable history. A reader consults that bounded history rather than scanning every agent.
Reloading at the same revision starts a new lineage: equal revision numbers alone cannot prove
equal contents.

Reports and contexts keep independent change histories keyed by session and task. Hooks and
closed markers distinguish node and task changes. Each mutation records its key under the lock
that protects the source data, before a subscriber can read the new value. Existing wakeups and
version counters remain in place. A delta accumulates all changes since a reader's cursor;
reading it never drains changes needed by another reader. Histories retain at most 4096 IDs;
an older boundary, a replaced source or an unclassified change requires a full rebuild.

These APIs identify candidates, not proof that a rendered row changed. They do not replace the
before/after source validation or establish a transaction between independent sources. SQLite
also remains conservative: a changed committed read mark invalidates its dependent data. Side
tables include launch options, starts, history, costs, rules and the orchestrator queue;
`note_side_write` preserving the domain cache does not make those writes irrelevant to views.
The current view readers still rebuild their sources; consuming the new deltas is separate work.

## Rules for new work

1. **A new screen reads the index.** If it needs something the index does not have, add it to
   `ReadIndex` (built in `Builder`, checked in `assert_index_matches`), never a walk over tasks,
   nodes or cards inside the view.
2. **No projections.** Nothing copies the whole domain, or runs a command on a copy, to read it.
   Screens, the feed and notifications read `DomainRuntime::read()`.
3. **A new button has a pure guard and an equivalence test.** Add its command to `guard_given`,
   have `apply` call that guard, build the button through `action()`, and extend
   `guards_refuse_what_the_commands_refuse` with its refusals.
4. **A new part of the index is built on the one before.** Group by id with `Touched`, keep the
   reading of what did not change, and let `assert_index_matches` hold it equal to a build from
   nothing; a part that walks every task or card on each revision costs the whole domain per command.
5. **Every family of views is in the budget test.** A new `Family` gets a key in
   `views_budget.rs` `keys()`; `every_family_of_views_is_measured` fails until it has one.
