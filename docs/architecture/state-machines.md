<!-- implements: state-machines -->
# State machines

Every explicit and implicit state machine of Alondra: its states, source of truth, invariants,
allowed and rejected transitions, terminals, persistence across restarts and concurrency. It also
lists the invalid states and transitions the code can reach, through retries, duplicates,
cancellations and concurrency, and the plan that fixes them. This is the single canonical file for
it: whoever changes one of these machines updates its section here in the same pull request.

Each section starts with a `toml state-machine` block: the code that defines the machine (`path::Symbol`, never a
line), where its truth lives, and, when one enum is its state, that enum's variants and terminals. The `state-files`
block in [M-STORE-12](#m-store-12--state-in-json-files-in-the-home-folder-implicit-machines-split-with-sqlite) names
the one writer of every state file, and the `timers` block in
[Timers that act on state](#timers-that-act-on-state-outside-obligation_policy) says of every time constant whether
it decides state or only paces. A block may also declare `initial` and `transitions` (`"From -> To"`): today
M-LIFE-1 (the task's phase), M-GH-2 (the merge attempt) and M-LIFE-9 (the node's phase). Every command the domain's
tests and the machine model run fails if it makes a move its block does not declare. `//tools:state_inventory_test` fails when the code and these blocks disagree (a
section, symbol, variant, state file, table, timer or state enum the other side lacks); what is not state is in
`tools/state_inventory_exempt.tsv` and what an open fix owns in `tools/state_inventory_known.tsv`. The judgment the
test cannot make is the review of the `state-machines` component (`specs/state-machines/`), with the questions of
[state-machines-review.md](state-machines-review.md).

- **Audited at**: commit `1567967b9` of `main` (2026-11-22).
- **Re-checked**: PRs #505, #507 and #536 against commit `3fc0370ea` (2026-11-22): M-LIFE-1, M-LIFE-10,
  M-LIFE-14, M-CARDS-10, M-CARDS-13 (new), M-ENGINE-4, M-ENGINE-5, M-ENGINE-10, M-ENGINE-25, M-PROV-8 and the
  timers table updated; F-LIFE-1, F-LIFE-2, F-CARDS-1, F-ENGINE-12 and H-CARDS-5 re-checked (still hold); new
  findings F-STORE-7 (fixed since by G3, #520) and F-CARDS-7. Text this re-check added or refreshed says "at `3fc0370ea`".
- **Re-checked**: PRs #516, #537, #540 and #541 against commit `68770a298` (2026-11-22): M-LIFE-5, M-LIFE-14,
  M-ENGINE-5, M-ENGINE-8, M-ENGINE-28 (new), M-GH-5, M-ORCH-1, M-ORCH-5, M-ORCH-6 (removed), M-ORCH-7, M-ORCH-13
  (new), M-PROV-4, M-PROV-9 and the timers table updated; F-ENGINE-1, F-ENGINE-5, F-STORE-3, F-STORE-4, F-GH-5,
  F-CARDS-1, F-ORCH-1, F-ORCH-2, F-ORCH-3, F-ORCH-6, F-PROV-2 and F-PROV-3 re-checked; H-ORCH-3 no longer reachable;
  new hypothesis H-ORCH-4; new evidence for the referred tasks. Text of this pass says "at `68770a298`".
- **Scope**: domain (`crates/domain`, `crates/domain-model`, `crates/core`), engine
  (`crates/engine-*`, `crates/daemon-*`, `crates/alondrad`), persistence (`crates/store-sqlite`
  and the JSON state files of the Alondra home), providers and agent hosts (`agent-host/`,
  `crates/provider-*`, `crates/agent-*`, `crates/codex-protocol`), the relay (`crates/relay`),
  clients (`crates/client-*`, `crates/cli*`, `crates/view-model`, `apple/`) and the machine
  model (`crates/machine-model`).
- **Out of scope**: `web/` (abandoned). Code that only formats or renders and holds no state.
- **Method**: reading the code only. No build, test or external tool was run. Every finding
  labelled CONFIRMED was traced end to end, each guard checked in the code, with no open
  assumption. HYPOTHESIS says exactly what is missing to confirm it.
- **Citations**: a place in the code is cited as `crates/<crate>/src/<file>.rs::Symbol` (a function, a type or a
  constant), never by a line number. `//tools:state_inventory_test` fails when a cited file does not define
  the symbol.
- **Limits**: the Apple apps were read, not run. Timing claims (how likely a race is) are
  estimates from the code paths, not measurements. Security-relevant findings, if any, are
  handled privately and are not part of this file.

Severity: **S1** data loss or corruption, or a task stuck with no way out; **S2** wrong visible
state, or duplicated or lost work that can be recovered; **S3** cosmetic or rare.

## Contents

1. [Findings by priority](#findings-by-priority)
2. [Fix groups](#fix-groups)
3. [Referred to the tasks that own them](#referred-to-the-tasks-that-own-them)
4. [Product decisions](#product-decisions)
5. Catalog and findings by area:
   [Task and node lifecycle](#task-and-node-lifecycle-life) ·
   [Cards, plans, documents and requests](#cards-plans-documents-and-requests-cards) ·
   [Engine](#engine-admission-host-ownership-machine-watch-and-transports-engine) ·
   [Persistence and restarts](#persistence-journals-deferred-effects-and-restarts-store) ·
   [Pull requests, worktrees, closing and retention](#pull-requests-merges-worktrees-closing-and-retention-gh) ·
   [Orchestrator and schedules](#orchestrator-and-schedules-orch) ·
   [Agent hosts and providers](#agent-hosts-and-providers-prov) ·
   [Devices, pairing, self-update and relay](#daemon-devices-pairing-self-update-and-relay-server) ·
   [Clients](#clients-terminal-transport-mcp-and-apple-apps-clients)

## Findings by priority

CONFIRMED findings that no other task owns, most severe first. The group column links each one
to its fix group and issue.

| Sev. | Finding | Probability | Group |
|---|---|---|---|
| S1 | **FIXED** [F-GH-2](#f-gh-2--an-already-answered-delete-unsaved-changes-card-deletes-the-recreated-worktree-of-a-reopened-task-on-every-closer-pass) · An already-answered "delete unsaved changes?" card deletes the recreated worktree of a reopened task, on every closer pass | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #518 |
| S1 | **FIXED** [F-GH-4](#f-gh-4--closing-a-task-with-a-merged-pr-deletes-the-branch-of-a-remote-less-repo-another-repo-with-commits-that-exist-only-there-pr-503) · Closing a task with a merged PR deletes the branch of a remote-less repo (another repo) with commits that exist only there (PR #503) | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #518 |
| S1 | **FIXED** [F-GH-10](#f-gh-10--a-delete-answer-about-a-launch-folder-the-domain-never-recorded-is-applied-again-on-every-closer-pass) · A «delete» answer about a launch folder the domain never recorded is applied again on every closer pass | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #548 review |
| S1 | **FIXED** [F-GH-11](#f-gh-11--the-startup-sweep-deletes-a-folder-another-finished-task-kept-with-leave-and-commits-not-pushed) · The startup sweep deletes a folder another finished task kept with «Leave», and commits not pushed | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #548 review |
| S1 | [F-STORE-7](#f-store-7--a-request-cleared-and-then-taken-back-by-its-task-leaves-its-cleared-row-and-the-daemon-no-longer-loads-its-state) · A request cleared and then taken back by its task leaves its «cleared» row, and the daemon no longer loads its state | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S1 | [F-ORCH-5](#f-orch-5--a-non-domain-error-in-the-schedule-runner-stops-the-whole-daemon-with-an-unreadable-optionstoml-it-enters-a-restart-loop) · A non-domain error in the schedule runner stops the whole daemon; with an unreadable `options.toml` it enters a restart loop | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S1 | [F-STORE-4](#f-store-4--a-released-task-whose-closed-task-nodesjson-entry-is-lost-is-left-without-a-node-forever-nothing-relaunches-it-or-says-so) · A released task whose `closed-task-nodes.json` entry is lost is left without a node forever: nothing relaunches it or says so | low | [G2](#g2--a-released-task-always-has-a-way-back) · #519 · fixed in #552 |
| S2 | [F-CARDS-1](#f-cards-1--a-request-whose-tasks-ended-depends-on-a-single-message-to-the-orchestrator-if-that-batch-does-not-close-it-it-stays-open-forever-with-no-result-card-issue-353) · A request whose tasks ended depends on a single message to the orchestrator: if that batch does not close it, it stays open forever with no result card (issue #353) | medium | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S2 | [F-CARDS-2](#f-cards-2--replacing-one-question-of-a-group-leaves-the-group-incomplete-forever-the-node-never-receives-the-other-answers) · Replacing one question of a group leaves the group incomplete forever: the node never receives the other answers | low | [G6](#g6--card-protocol-replacements-approvals-and-stale-deliveries) · #523 · fixed in #551 |
| S2 | [F-CARDS-3](#f-cards-3--requesting-changes-or-just-replying-on-an-already-approved-plan-while-its-task-closes-disapproves-it-but-leaves-the-implementation-request-alive-the-plan-is-implemented-twice-or-with-the-old-version) · Requesting changes (or just replying) on an already approved plan while its task closes disapproves it but leaves the implementation request alive: the plan is implemented twice or with the old version | low-medium | [G6](#g6--card-protocol-replacements-approvals-and-stale-deliveries) · #523 · fixed in #551 |
| S2 | [F-CARDS-4](#f-cards-4--a-new-revision-of-a-document-leaves-dead-the-final-delivery-that-carries-the-previous-one-neither-accepting-nor-requesting-changes-works-and-nobody-returns-it) · A new revision of a document leaves dead the final delivery that carries the previous one: neither accepting nor requesting changes works and nobody returns it | low | [G6](#g6--card-protocol-replacements-approvals-and-stale-deliveries) · #523 · fixed in #551 |
| S2 | [F-CARDS-5](#f-cards-5--replacing-the-current-final-delivery-with-a-card-that-is-not-another-final-delivery-withdraws-it-without-returning-it-the-task-stays-delivered-with-no-card-for-the-user) · Replacing the current final delivery with a card that is not another final delivery withdraws it without returning it: the task stays "Delivered" with no card for the user | low-medium | [G6](#g6--card-protocol-replacements-approvals-and-stale-deliveries) · #523 · fixed in #551 |
| S2 | **FIXED** [F-CLIENTS-A1](#f-clients-a1--a-notification-answer-that-did-not-reach-the-mac-only-goes-out-when-that-macs-feed-reconciles-with-several-macs-the-one-for-a-non-selected-mac-waits-until-the-user-switches-to-it) · A notification answer that did not reach the Mac only goes out when that Mac's feed reconciles; with several Macs, the one for a non-selected Mac waits until the user switches to it | low | [G10](#g10--apple-apps-optimistic-actions-and-per-mac-state) · #527 · fixed |
| S2 | **FIXED** [F-CLIENTS-A2](#f-clients-a2--in-tasks-and-in-the-task-detail-iphone-the-optimistic-action-has-no-notice-at-30-s-withdrawing-a-request-deleting-completed-or-cancellingpausing-a-task-stays-hidden-while-the-mac-does-not-confirm) · In Tasks and in the task detail (iPhone) the optimistic action has no notice at 30 s: withdrawing a request, deleting Completed or cancelling/pausing a task stays hidden while the Mac does not confirm | medium | [G10](#g10--apple-apps-optimistic-actions-and-per-mac-state) · #527 · fixed |
| S2 | **FIXED** [F-CLIENTS-A3](#f-clients-a3--qr-pairing-fails-halfway-if-the-access-token-expires-or-there-is-a-cut-while-waiting-for-the-macs-approval-the-mac-can-be-left-with-a-device-without-keys) · QR pairing fails halfway if the access token expires or there is a cut while waiting for the Mac's approval; the Mac can be left with a device without keys | medium | [G10](#g10--apple-apps-optimistic-actions-and-per-mac-state) · #527 · fixed |
| S2 | **FIXED** [F-CLIENTS-A4](#f-clients-a4--after-switching-mac-the-live-activity-keeps-showing-the-previous-macs-frozen-numbers-as-just-measured-and-covers-the-sealed-reports-the-relay-brings-from-it) · After switching Mac, the Live Activity keeps showing the previous Mac's frozen numbers as "just measured" and covers the sealed reports the relay brings from it | medium | [G10](#g10--apple-apps-optimistic-actions-and-per-mac-state) · #527 · fixed |
| S2 | **FIXED** [F-CLIENTS-R1](#f-clients-r1--the-tui-automatic-restart-throws-away-answers-not-yet-confirmed) · The TUI automatic restart throws away answers not yet confirmed | medium | [G9](#g9--terminal-client-and-local-pairing-recover-by-themselves) · #526 · fixed |
| S2 | **FIXED** [F-CLIENTS-R4](#f-clients-r4--a-terminal-whose-local-device-was-removed-stays-locked-out-forever) · A terminal whose local device was removed stays locked out forever | low | [G9](#g9--terminal-client-and-local-pairing-recover-by-themselves) · #526 · fixed |
| S2 | [F-ENGINE-1](#f-engine-1--the-slot-of-an-admitted-start-expires-after-3-min-even-if-the-node-does-not-exist-yet-the-gate-admits-above-the-limit) · The slot of an admitted start expires after 3 min even if the node does not exist yet: the gate admits above the limit | low | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S2 | **FIXED** [F-ENGINE-12](#f-engine-12--a-retake-in-progress-and-the-adoption-of-a-model-transition-take-the-same-host-at-once-a-false-host-lost-card-or-two-live-owners-for-one-agent-formerly-h-engine-1) · A retake in progress and the adoption of a model transition take the same host at once: a false "host lost" card, or two live `Owner`s for one agent | low | [G8](#g8--one-owner-per-host-and-provider-facts-in-order) · #525 · fixed in #613 |
| S2 | [F-ENGINE-3](#f-engine-3--the-pause-of-a-queued-task-lives-in-admissionjson-apart-from-launch_queue-it-can-be-lost-duplicated-or-stay-forever) · The pause of a queued task lives in `admission.json`, apart from `launch_queue`: it can be lost, duplicated or stay forever | — | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S2 | [F-ENGINE-6](#f-engine-6--the-watch-advances-the-disk-incident-on-every-look-not-on-every-sample-with-watched-volumes-any-domain-change-restarts-the-recovery-and-without-them-one-sample-counts-twice) · The watch advances the disk incident on every look, not on every sample: with watched volumes any domain change restarts the recovery (and without them one sample counts twice) | medium | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S2 | [F-ENGINE-7](#f-engine-7--the-stretches-of-build-volumes-do-not-survive-a-restart-working-nodes-then-reserve-at-most-1-gb-there) · The stretches of build volumes do not survive a restart: working nodes then reserve at most 1 GB there | medium | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · no longer applies (`e7b898c30`) |
| S2 | [F-ENGINE-9](#f-engine-9--a-volume-that-is-not-a-build-volume-can-stay-learned-forever-and-hold-every-start-and-the-turns) · A volume that is not a build volume can stay learned forever and hold every start and the turns | low | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · no longer applies (`e7b898c30`) |
| S2 | **FIXED** [F-GH-1](#f-gh-1--the-watcher-closes-on-github-the-pr-of-a-task-the-user-just-reopened-or-that-another-task-just-took) · The watcher closes on GitHub the PR of a task the user just reopened (or that another task just took) | low-medium | [G7](#g7--github-no-closing-merging-or-reading-against-a-stale-picture) · #524 |
| S2 | **FIXED** [F-GH-3](#f-gh-3--the-startup-sweep-of-cancelled-tasks-deletes-a-worktree-that-task-handed-to-another-if-the-other-is-already-closing-or-the-user-kept-it) · The startup sweep of cancelled tasks deletes a worktree that task handed to another, if the other is already closing or the user kept it | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #518 |
| S2 | [F-GH-5](#f-gh-5--post-merge-work-declared-and-the-node-idle-the-task-stays-working-forever-its-host-is-never-released-and-it-holds-a-slot) · Post-merge work declared and the node idle: the task stays "Working" forever, its host is never released and it holds a slot | medium-low | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S2 | **FIXED** [F-GH-7](#f-gh-7--a-merge-that-github-blocks-for-a-required-review-goes-back-to-the-node-and-invalidates-the-users-acceptance-in-a-loop) · A merge that GitHub blocks for a required review goes back to the node and invalidates the user's acceptance, in a loop | medium | [G7](#g7--github-no-closing-merging-or-reading-against-a-stale-picture) · #524 |
| S2 | **FIXED** [F-GH-8](#f-gh-8--the-github-api-limit-still-raises-technical-cards-one-per-pr-in-the-watcher-and-another-per-pr-in-the-merger) · The GitHub API limit still raises technical cards: one per PR in the watcher and another per PR in the merger | low | [G7](#g7--github-no-closing-merging-or-reading-against-a-stale-picture) · #524 |
| S2 | [F-LIFE-1](#f-life-1--an-unstarted-task-that-waits-for-other-tasks-shows-as-queued-slot-wait-not-waiting-for-tasks) · An unstarted task that waits for other tasks shows as "Queued" (slot wait), not "Waiting for tasks" | high | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S2 | [F-LIFE-2](#f-life-2--reopening-a-task-whose-sdk-node-the-user-left-open-creates-a-claude---bg-execution-nobody-runs) · Reopening a task whose SDK node the user left open creates a `claude --bg` execution nobody runs | low | [G2](#g2--a-released-task-always-has-a-way-back) · #519 · fixed in #552 |
| S2 | [F-ORCH-1](#f-orch-1--a-daemon-restart-in-the-middle-of-a-batch-stops-the-orchestrator-until-the-user-answers-a-card) · A daemon restart in the middle of a batch stops the orchestrator until the user answers a card | medium | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S2 | [F-ORCH-2](#f-orch-2--replanning-reminders-feed-themselves-one-batch-per-reminder-without-end) · Replanning reminders feed themselves: one batch per reminder, without end | low-medium | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S2 | [F-ORCH-3](#f-orch-3--after-24-h-of-launch-failures-requests-are-left-untreated-and-the-watchdog-restarts-in-vain-every-5-min) · After 24 h of launch failures, requests are left untreated and the watchdog restarts in vain every 5 min | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S2 | [F-ORCH-4](#f-orch-4--a-scheduled-launch-that-did-start-is-considered-failed-after-a-restart-and-answering-the-card-cancels-the-live-task) · A scheduled launch that did start is considered failed after a restart, and answering the card cancels the live task | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S2 | **FIXED** [F-PROV-1](#f-prov-1--a-usage-reading-measured-before-a-limit-erases-it-when-it-arrives-later-the-account-reads-as-having-margin-again) · A usage reading measured before a limit erases it when it arrives later: the account reads as having margin again | low | [G8](#g8--one-owner-per-host-and-provider-facts-in-order) · #525 · fixed in #613 |
| S2 | **FIXED** [F-SERVER-D1](#f-server-d1--a-transient-failure-on-the-first-enrollment-permanently-revokes-a-devices-relay-access-while-it-still-shows-as-paired) · A transient failure on the first enrollment permanently revokes a device's relay access while it still shows as paired | medium-low | [G11](#g11--devices-relay-and-self-update) · #528 · fixed |
| S2 | **FIXED** [F-SERVER-D4](#f-server-d4--if-the-macs-own-terminal-is-revoked-the-tui-stays-on-device-not-paired-forever) · If the Mac's own terminal is revoked, the TUI stays on «device not paired» forever | low | [G9](#g9--terminal-client-and-local-pairing-recover-by-themselves) · #526 · fixed |
| S2 | **FIXED** [F-SERVER-R4](#f-server-r4--if-live-activity-pruning-fails-after-a-revocation-the-removed-mac-keeps-the-live-activity-alive-indefinitely) · If Live Activity pruning fails after a revocation, the removed Mac keeps the Live Activity alive indefinitely | low | [G11](#g11--devices-relay-and-self-update) · #528 · fixed |
| S2 | [F-STORE-1](#f-store-1--a-second-process-applies-restart-recovery-to-the-live-database) · A second process applies restart recovery to the live database | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S2 | [F-STORE-2](#f-store-2--alondrad---preflight-does-not-exercise-the-json-files-the-real-startup-requires) · `alondrad --preflight` does not exercise the JSON files the real startup requires | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S3 | [F-CARDS-6](#f-cards-6--createtask-and-setdependencies-accept-an-already-cancelled-dependency-the-task-is-born-waiting-for-something-that-will-not-come-issue-323) · `CreateTask` and `SetDependencies` accept an already cancelled dependency: the task is born waiting for something that will not come (issue #323) | medium | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S3 | [F-CARDS-7](#f-cards-7--clear-completed-takes-a-closed-request-whose-last-task-is-still-ending-which-the-tasks-list-now-shows-as-active-536) · «Clear completed» takes a closed request whose last task is still ending, which the Tasks list now shows as active (#536) | medium | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 |
| S3 | **FIXED** [F-CLIENTS-A5](#f-clients-a5--if-preparing-an-answer-fails-the-queue-iphone-and-the-sidebar-mac-leave-the-card-sending-forever) · If preparing an answer fails, the queue (iPhone) and the sidebar (Mac) leave the card "sending" forever | low | [G10](#g10--apple-apps-optimistic-actions-and-per-mac-state) · #527 · fixed |
| S3 | **FIXED** [F-CLIENTS-R2](#f-clients-r2--direct-http-route-a-refusal-from-the-mac-is-read-as-cut-midway) · Direct HTTP route: a refusal from the Mac is read as "cut midway" | low | [G9](#g9--terminal-client-and-local-pairing-recover-by-themselves) · #526 · fixed |
| S3 | **FIXED** [F-CLIENTS-R3](#f-clients-r3--the-tui-accepts-an-old-home-that-arrives-late-and-overwrites-the-new-one) · The TUI accepts an old home that arrives late and overwrites the new one | low | [G9](#g9--terminal-client-and-local-pairing-recover-by-themselves) · #526 · fixed |
| S3 | [F-ENGINE-10](#f-engine-10--disk_room_for-decides-the-next-one-goes-alone-with-a-disk_working-that-pace-can-empty-mid-call) · `disk_room_for` decides "the next one goes alone" with a `disk_working` that `pace` can empty mid-call | very | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S3 | **FIXED** [F-ENGINE-11](#f-engine-11--two-states-of-the-hook-transport-are-unreachable-and-their-documentation-describes-behaviour-that-does-not-exist) · Two states of the hook transport are unreachable and their documentation describes behaviour that does not exist | always | [G12](#g12--the-architecture-docs-match-the-code) · #529 · fixed in #624 |
| S3 | [F-ENGINE-2](#f-engine-2--auto_launch-admissions-that-never-launch-hold-a-slot-for-up-to-3-min) · `auto_launch` admissions that never launch hold a slot for up to 3 min | low | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S3 | [F-ENGINE-4](#f-engine-4--a-turn-with-a-granted-slot-loses-its-place-in-the-queue-after-a-restart) · A turn with a granted slot loses its place in the queue after a restart | medium | [G4](#g4--the-admission-gate-counts-what-is-really-running) · #521 · fixed in `e7b898c30` |
| S3 | **FIXED** [F-ENGINE-5](#f-engine-5--task-statesmd-describes-a-timer-that-no-longer-exists-and-omits-the-ones-that-do) · `task-states.md` describes a timer that no longer exists and omits the ones that do | not | [G12](#g12--the-architecture-docs-match-the-code) · #529 · fixed in #624 (the part not referred) |
| S3 | **FIXED** [F-ENGINE-8](#f-engine-8--own_worktree-does-not-delete-the-worktree-of-a-task-that-ended-while-starting-the-domain-command-rejects-it-before-reaching-that-branch) · `own_worktree` does not delete the worktree of a task that ended while starting: the domain command rejects it before reaching that branch | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #518 |
| S3 | **FIXED** [F-GH-6](#f-gh-6--an-attachment-of-a-user-message-to-an-open-task-is-deleted-after-30-days-even-though-the-task-is-still-open) · An attachment of a user message to an open task is deleted after 30 days even though the task is still open | low | [G1](#g1--never-delete-what-a-live-task-or-the-user-still-owns) · #518 |
| S3 | **FIXED** [F-GH-9](#f-gh-9--the-merger-rereads-github-on-every-domain-commit-for-a-pr-closed-outside-or-with-a-new-head-until-the-watcher-sees-it) · The merger rereads GitHub on every domain commit for a PR closed outside or with a new head, until the watcher sees it | medium | [G7](#g7--github-no-closing-merging-or-reading-against-a-stale-picture) · #524 |
| S3 | [F-ORCH-6](#f-orch-6--the-orchestrators-progress-marks-have-done-nothing-since-277) · The orchestrator's progress marks have done nothing since #277 | low | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S3 | [F-ORCH-7](#f-orch-7--an-accepted-cancellation-http-200-can-be-lost-orchestratorjson-is-written-without-a-lock-from-two-threads) · An accepted cancellation (HTTP 200) can be lost: `orchestrator.json` is written without a lock from two threads | very | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |
| S3 | [F-ORCH-8](#f-orch-8--create_task-carries-no-priority-and-automatic-launch-wakes-in-the-same-commit-issue-352) · `create_task` carries no priority and automatic launch wakes in the same commit (issue #352) | medium | [G5](#g5--every-request-and-task-has-someone-who-moves-it-next) · #522 · fixed |
| S3 | **FIXED** [F-SERVER-D5](#f-server-d5--a-direct-request-from-a-revoked-or-conflicting-id-reaches-the-user-approval-fails-with-500-and-the-client-ends-up-seeing-expired) · A direct request from a revoked or conflicting id reaches the user, approval fails with 500 and the client ends up seeing «Expired» | low | [G11](#g11--devices-relay-and-self-update) · #528 · fixed |
| S3 | **FIXED** [F-SERVER-D7](#f-server-d7--a-failed-brew-upgrade-blocks-self-update-of-that-version-until-another-one-is-released) · A failed `brew upgrade` blocks self-update of that version until another one is released | medium | [G11](#g11--devices-relay-and-self-update) · #528 · fixed |
| S3 | **FIXED** [F-SERVER-R6](#f-server-r6--a-crash-between-take-and-the-send-leaves-live--someno-token-and-blocks-the-start-for-up-to-7-h-45) · A crash between `take` and the send leaves `live = Some(no token)` and blocks the start for up to 7 h 45 | low | [G11](#g11--devices-relay-and-self-update) · #528 · fixed |
| S3 | [F-STORE-3](#f-store-3--retry-of-an-uncertain-orchestrator-message-older-than-24-h-discards-itself) · "Retry" of an uncertain orchestrator message older than 24 h discards itself | medium | [G3](#g3--the-daemon-survives-its-own-restarts-and-recoverable-errors) · #520 · fixed in `2fc1e9349` |

Hypotheses (not counted above) are listed at the end of each area, with what is missing to
confirm them. The fix work does not treat a hypothesis as fixed: it either confirms it with a
failing test first or leaves it listed.

## Fix groups

Related causes are grouped so that one change fixes them together. Each group is one GitHub
issue. The groups are independent unless *Depends on* says otherwise; the order below is the
order of priority.

Every test named here follows the repository's rules: the lowest layer that shows the bug, a
virtual clock and barriers for timing and concurrency, no sleeps, and no external tools (git,
gh, claude, codex, node, launchctl, real hosts or scripts as doubles): the port doubles
(`engine-doubles`, `Worktrees`, `Disk`, `GitHub`, …) stand in for them. Each fix is proved by
ablation: revert the fix, see the new test fail, restore it, see it pass. The per-finding
sections in the catalog give the exact test, the expected failure today and what to revert.

### G1 · Never delete what a live task or the user still owns

**Status**: FIXED (PR #548). Each finding below carries its test and ablation.

Issue: #518 · Severity: S1 · Findings: F-GH-2, F-GH-4, F-GH-3, F-GH-6, F-ENGINE-8 and the
`files/` retention decision · Depends on: none.

- **Expected behaviour**: an answered «discard the unsaved changes?» card is applied once, only while
  its task is still cancelled and the path's record is still `KeptByUser`, and leaves a record that
  it was applied; `in_use` counts the task itself when it has not ended. A branch is deleted only
  when the pull request whose head is that branch, in that repository, merged, or when the branch
  holds no commit that a remote or the default branch lacks; never in a repository without a remote
  on the strength of another repository's merged PR. The startup sweep of cancelled tasks reads how
  each launch folder's record ended and never touches one handed over or kept by the user. A worktree
  of a task that ended while it was starting is removed then, not at the next start. Retention keeps
  a message's attachments while its task is open, and deletes only inside Alondra's known folders of
  `files/`; anything else is listed, never deleted (user decision).
- **Files**: `crates/engine-worktrees/src/ended_worktrees.rs`, `task_worktrees.rs`,
  `crates/system/src/worktree.rs` (the branch decision as a pure function of facts),
  `crates/engine-doubles/src/worktrees.rs` and its contract, `crates/engine-ports/src/files_retention.rs`,
  the store retention of attachments, `docs/on-your-mac.md`.
- **Tests**: engine tests of the closer and of `cancelled_worktrees` with the `Worktrees`/`Disk`
  doubles (cancel with a dirty worktree, answer «delete», reopen, the double recreates the folder with
  an uncommitted file, run another closer pass: the folder must stay); a pure test of the branch
  decision and a `Worktrees` contract case for a repository without a remote; a retention test with
  an unknown top-level entry older than 30 days and an attachment of an open task.

### G2 · A released task always has a way back

Issue: #519 · Severity: S1 · Findings: F-STORE-4, F-LIFE-2, H-LIFE-4 · Depends on: none ·
Related: issue #323 (new evidence).

- **Expected behaviour**: whether a released task relaunches by itself or asks the user is a domain
  fact written in the same transaction as `ReleaseTask`/`RecordNodeEnd`, not a JSON file written
  afterwards. The domain's own `Ownerless` detection (`holder()`, today only called from tests) runs
  in production and turns any open task nobody holds into a relaunch or a card. Reopening a task whose
  SDK node the user kept open reopens it without a node, and the gate starts a new SDK execution that
  resumes the saved session (default decision); the domain never records a `--bg` execution on an SDK
  node.
- **Files**: `crates/daemon-engine/src/node_exit.rs`, `live.rs`, `crates/engine-sdk/src/task_closer.rs`,
  `auto_launch.rs`, `start_retries.rs`, `crates/daemon-engine/src/start_failures.rs`,
  `crates/domain-model/src/ownership.rs`, `rules.rs` (release and reopen), `crates/views/src/tasks.rs`.
- **Tests**: a domain test that releases a task and checks the relaunch fact is in the same commit; an
  engine test that releases a task, drops the in-memory/JSON entry (simulated crash between the two
  writes) and checks the task is relaunched or asked about; a domain test for reopen with a kept SDK
  node. Ablation: write the fact after the commit again and see the test fail.
- **Status: fixed** in #552 (commit `56d796f26`, from `main` at `10ebafced`). Before the fix, `main` at
  `10ebafced` still had all three: the entry lived only in `closed-task-nodes.json`, `holder()` was only called from
  tests, and `ReopenTask` decided `Admitted{execution: None}` for a kept node. Final behaviour:
  - `ReleaseTask` carries `relaunch` (who starts the next node) and the closed node's `cwd`; the rule stores
    `Task.released = ClosedNode{name, cwd, relaunch}` in the same transaction, and the store keeps it in the table
    `task_released_nodes`, written by the same commit. The release `RecordNodeEnd` makes for a task that went back to
    work stores `ClosedNode{…, relaunch: ByItself}` the same way. `materialize` clears it when a node takes the task
    or the task ends or starts ending. `closed-task-nodes.json` is no longer written or read; a daemon that starts
    deletes the old file. Every reader (`auto_launch::pass`, `start_failures::facts`, `relaunch_from`, the replace
    path, the server's Tasks lists) reads `Task.released`.
  - `DomainState::react`, which the daemon runs on every automatic-launch pass (`start_retries::react`), now asks
    `holder()`: an unstarted task launched before, with no node, no open card and no record of its closed node, is
    `Ownerless` and gets the `NodeClosed` card («Relaunch or cancel»). Its «try again» relaunches it
    (`start_retries::retry` relaunches any task launched before, and `relaunch_from` no longer needs the record: it
    takes the task's worktree, then the project). This also covers a task an older daemon released whose file entry
    was lost before the upgrade.
  - `ReopenTask` never keeps the node: every reopened task is left with no node and no execution, goes back to the
    launch queue with its seniority, and the gate's SDK start resumes the saved session (`pending_reopening`). The
    domain no longer records a `claude-bg` execution on reopen.
  - A task whose move to another account is done and owes its start (`Start::Moving`, M-ENGINE-7) is not
    `Ownerless`: it waits for room with no card.
  - Evidence (tests, each ablated by hand; output in #552):
    `domain-model` `tests::a_released_task_keeps_who_starts_its_next_node_in_the_commit_that_releases_it`,
    `ownership_tests::a_released_task_with_no_record_of_its_closed_node_is_put_to_the_user`,
    `sdk_node_tests::a_task_reopened_with_its_sdk_node_kept_by_the_user_waits_for_a_new_execution_that_is_heard`;
    `engine-sdk` `auto_launch::tests::a_node_alondra_closed_is_relaunched_by_itself_by_the_daemon_that_restarts_after_it`
    (release, the old file cannot be written, restart: relaunched by itself, no card) and
    `auto_launch::tests::a_task_reopened_with_its_node_kept_by_the_user_gets_a_new_execution_that_resumes_its_session`.

### G3 · The daemon survives its own restarts and recoverable errors

Issue: #520 · Severity: S1 (F-STORE-7, F-ORCH-5), S2 otherwise · Findings: F-STORE-7, F-ORCH-5, F-ORCH-1,
F-ORCH-3, F-ORCH-4, F-ORCH-6, F-ORCH-7, F-STORE-1, F-STORE-2 (the part not referred), F-STORE-3 · Depends on:
none · **Fixed in `2fc1e9349`**: every finding was reproduced on `main` (093f26be0) by its new test, failing, before the
fix; the ablation output is in the pull request.

- **Expected behaviour**: a failure of one scheduled run (unreadable options, a launch error, a
  non-ordinary claim error) is recorded on that run and the schedule worker goes on; only storage
  errors stop the daemon, if that policy stays. A batch of the orchestrator cut by a restart resumes
  without the user (default decision). Boot failures of the orchestrator never leave requests
  untreated for 24 h. A scheduled launch that did start is recognised as started after a restart, and
  answering its card never cancels the live task. `orchestrator.json` has one writer. A second process
  never applies restart recovery to the live database. `--preflight` reads every JSON file startup
  requires. A manual retry of an expired orchestrator message is refused with a clear message. The
  orchestrator's progress marks either drive its watchdog again or are removed. Every field of the domain state the
  store keeps in a side table is written both ways: a request that stops being cleared loses its `cleared_requests`
  row in the same commit, so a reload reads what was committed.
- **Files**: `crates/store-sqlite/src/repository.rs` (request side tables), `crates/engine-sdk/src/domain_schedule_runner.rs`, `crates/alondrad/src/lib.rs`,
  `crates/engine-sdk/src/domain_orchestrator.rs` and the orchestrator inbox steps, the store's
  startup recovery, `crates/daemon-server/src/auth.rs` (preflight reads), the delivery CLI.
- **Tests**: `run_cycle` with a pending run and an invalid `options.toml` returns `Ok` and leaves the
  run pending with its reason (today `Err`; ablation: restore the `?` at `crates/engine-sdk/src/domain_schedule_runner.rs::dispatch_pending`);
  the orchestrator restart test through the path real startup takes (today the test only exercises
  `recover()`); a store test opening a second recovery against a live database.
- **Final behaviour** (what the code does since the fix):
  - F-STORE-7: saving a request that is no longer cleared deletes its `cleared_requests` row, so a request a task
    took back (`AdoptOpenPr`, `reopen_requests_with_open_tasks`) loads open after a restart.
  - F-ORCH-5: a scheduled run's failure is that run's: unreadable settings leave it Pending with the launch refusal
    `launch_failed` and the detail «Alondra's settings file can't be read: …» (the reasons `launch_refusals`
    accepts are a closed SQL set; a new one would need a schema migration), its slot goes back to the gate and the
    next cycle retries it; any other non-storage error of one run is logged and the other runs go on.
    Only a storage error (`StoreError::Storage` or SQLite) still stops the schedule worker, and the daemon with it.
  - F-ORCH-4: an uncertain scheduled launch whose task already has a node is recorded Handed to that node; only a
    task without a node fails its run. Answering a «could not start» card never cancels or relaunches a task that
    has a node.
  - F-ORCH-1: on SIGTERM, a new release or a handover the daemon writes `cut_by_shutdown` (the active batch) into
    `orchestrator.json`. The next start resumes that batch without a card: confirmed effects are handed off, a
    batch with no effect is offered again, and unconfirmed operations go to the next batch as evidence in its
    handoff. A batch cut any other way (a crash that also lost its terminal report) keeps asking: it may have lost
    a refusal, which existing tests protect (`a_claude_denial_cannot_be_replayed_…`).
  - F-ORCH-3: when the messages a failed start was retrying have all expired, the failure no longer holds the inbox:
    `last_error`, `failure` and `retry_at` are cleared and `settle` sends the open requests back. The watchdog
    no longer restarts the executor while a start's backoff is waiting.
  - F-ORCH-6: batch claim, host start, `handled`, recovery and each tool operation's admission and end count as
    progress again (`note_orchestrator_progress`); the read `orchestrator_progress` is `#[must_use]`.
  - F-ORCH-7: `orchestrator.json` has one writer at a time (`Orchestrator.record`); the cancel and the host's start
    read, change and write their field under that lock, so neither lands between the other's read and write.
  - F-STORE-1: the daemon holds `daemon.lock` exclusively before it opens the domain database; a second `alondrad`
    on the same HOME is refused before its restart recovery runs. The file names its holder (pid and start time):
    when that process is dead and a child it was starting still has the lock, the next daemon waits for the
    kernel's unlock event instead of refusing. `--test-service-push` never opens the domain
    database: it reads the service's devices and sends (the documented default was «sent by the live daemon through
    its API»; the push needs nothing from the domain, so the diagnostic process simply no longer opens it).
  - F-STORE-2 (the part not referred): the preflight snapshot also carries `domain-capabilities.json`,
    `devices.json`, `options.toml`, `options.pending`, `orchestrator.json` and `admission.json`, with their bytes and
    permission bits, so a file the real startup refuses makes preflight fail. The binary smoke test stays with the
    tests-by-layer work.
  - F-STORE-3: retrying an uncertain orchestrator message older than 24 h is refused with `delivery_expired` («…more
    than 24 hours old… discard it instead»); discarding it still works.
- **Tests** (each failed on `main` before its fix): `store-sqlite` `tests::a_cleared_request_its_ended_task_takes_back_loads_open_after_a_restart`,
  `tests::retrying_an_uncertain_orchestrator_message_past_its_24_hours_is_refused_and_discarding_it_works`;
  `engine-sdk` `domain_schedule_runner::tests::unreadable_settings_leave_a_pending_run_waiting_with_its_reason_and_the_runner_going_on`,
  `…::a_launch_cut_after_its_node_was_admitted_is_handed_to_that_node_and_answering_never_cancels_it`,
  `…::answering_a_failed_launch_card_leaves_a_task_that_got_its_node_running`; `engine-kernel`
  `batch_operations::tests::admitting_and_finishing_a_tool_operation_each_count_as_orchestrator_progress`;
  `engine-orchestrator` `recovery_decisions::a_batch_cut_by_the_daemons_stop_is_offered_again_on_the_next_start_without_a_card`,
  `…::a_batch_cut_by_the_daemons_stop_hands_its_unconfirmed_operation_to_the_next_batch_as_evidence`,
  `…::a_batch_cut_without_the_daemons_stop_still_asks_before_anything_runs_again` (guard, passes before and after),
  `tests::the_hosts_start_holds_the_record_from_its_read_to_its_write_so_a_cancel_cannot_land_in_between`,
  `tests::a_request_whose_message_expired_during_failed_starts_goes_back_to_the_orchestrator`,
  `watchdog::tests::the_watchdog_waits_out_a_failed_starts_backoff`; `alondrad`
  `startup_tests::a_second_daemon_is_refused_before_its_restart_recovery_touches_the_live_daemons_deliveries`;
  `daemon-server` `preflight::tests::preflight_refuses_a_state_file_the_real_startup_cannot_read`.

### G4 · The admission gate counts what is really running

Issue: #521 · Severity: S2 · Findings: F-ENGINE-1, F-ENGINE-2, F-ENGINE-3, F-ENGINE-4,
F-ENGINE-6, F-ENGINE-7, F-ENGINE-9, F-ENGINE-10 · Depends on: none · Related: issue #352 (F-ENGINE-2).

- **Expected behaviour**: a slot is held from admission until the node exists or the launch fails,
  not for a fixed 3 minutes; an `auto_launch` admission that does not launch gives its slot back at
  once. The pause of a queued task is a domain fact (default decision). A turn granted a slot keeps
  its place across a restart. The disk incident advances per sample, not per look. Build-volume spans
  survive a restart. A volume that is not a build volume is never learned as one. `disk_room_for`
  reads one consistent snapshot.
- **Files**: `crates/engine-ports/src/admission.rs` and the gate, `crates/engine-sdk/src/auto_launch.rs`,
  `crates/daemon-engine/src/machine_watch.rs`, `disk_peaks.rs`, the launch queue in the store.
- **Tests**: gate tests with a virtual clock (admit, advance past 3 minutes without a node, ask again:
  today it admits above the limit); machine-watch tests feeding samples and looks separately; a
  restart test of the queue position.
- **Status**: fixed in `e7b898c30`. On 2026-11-23 the user decided that Alondra watches only the Mac's
  own disk (its system and data volume, the one that can stop nodes) and that learning build
  volumes goes whole, with no rule to forget them: F-ENGINE-7 and F-ENGINE-9 no longer apply, and
  F-ENGINE-6 and F-ENGINE-10 are fixed on that disk alone. Final behaviour:
  - a start holds its slot from its admission until its node exists or its launch ends
    (`holds_slot`), and an `auto_launch` admission that does not launch gives it back at once
    (`Admitted` guard);
  - the pause of a queued task is the domain fact `Task::paused_in_queue` (`PauseQueuedTask`,
    `ResumeQueuedTask`); its launch keeps its row in `launch_queue`, closing the task clears it, and
    a pause an older daemon kept in `admission.json` is handed to the domain once;
  - a turn given a slot keeps its age in `admission.json` (`Saved::granted`) until it is taken;
  - the disk incident counts only new samples (`pace` says whether the sample was new);
  - `disk_room_for` reads and decides under one lock;
  - the `Disk` port only reads a path's space; a launch reads the space of its worktree's folder
    once, and no other volume is watched, learned, reserved or named on a card.
  Tests, each failing without its fix: `admission::tests::a_start_whose_launch_outlasts_three_minutes_keeps_its_slot_until_the_launch_ends`,
  `auto_launch::tests::an_automatic_start_that_gives_way_gives_its_slot_back`,
  `queue_pause_tests::cancelling_a_task_paused_in_the_queue_ends_its_pause`,
  `admission::tests::a_queue_pause_an_older_daemon_kept_in_the_gates_file_becomes_the_domains`,
  `admission::tests::a_turn_given_a_slot_keeps_its_place_in_the_queue_across_a_restart`,
  `machine_watch::tests::a_second_look_at_the_same_sample_moves_no_recovery`.

### G5 · Every request and task has someone who moves it next

Issue: #522 · Severity: S2 · Findings: F-CARDS-1, F-CARDS-6, F-ORCH-2, F-ORCH-8, F-LIFE-1,
F-GH-5, F-CARDS-7 (added on 2026-11-22 by the user's decision, after the re-check of #536) · Depends on: none · Related: issues #353, #323, #350, #352.

**Status: fixed** in #553 (phase 5 of the fix plan). Each finding below says what
changed and which test proved it; every new test was seen failing with its fix removed.

- **Expected behaviour**: a request whose tasks all ended is reminded to the orchestrator at most
  twice, then Alondra closes it with its own «Done» card (user decision). `CreateTask` and
  `SetDependencies` refuse a dependency that is already cancelled, like `SetRelations` does. Replan
  reminders do not feed themselves: only rests caused by other work remind, and after K reminders the
  task shows a factual state (default decision). `create_task` carries its priority before
  auto-launch can wake. A task that waits for other tasks shows «waiting for tasks», never «queued»,
  because the aggregate records the dependency wait (default decision). «Clear completed» takes only what the list shows as completed: never a closed request one of whose tasks is still ending (F-CARDS-7). After a merge, a turn that
  ends idle without declaring post-merge work again ends that work (documented rule).
- **Files**: `crates/domain-rules/src/rules.rs` (request closing, dependencies, post-merge) and its
  guards in `crates/domain-model/src/checks.rs`,
  `crates/domain-model/src/situation.rs`, `crates/domain/src/lifecycle.rs`, the orchestrator inbox
  (`orchestrator_inbox` steps/settle), `crates/engine-sdk/src/auto_launch.rs`.
- **Tests**: domain tests for each rule (a request with all tasks ended and two unanswered reminders
  ends Done; a dependency on a cancelled task is refused; a dependent task's `Situation` is
  «waiting for tasks»; post-merge declared, merge, idle turn end: the work ends); an orchestrator inbox
  test counting batches for an undecided replan.

### G6 · Card protocol: replacements, approvals and stale deliveries

Issue: #523 · Severity: S2 · Findings: F-CARDS-2, F-CARDS-3, F-CARDS-4, F-CARDS-5 · Depends
on: none · Related: issue #317 · **Status**: fixed in #551 (commit `60d638a0e`). The four findings
were reproduced on `main` at `10ebafced` by the tests of `crates/domain-model/src/card_protocol_tests.rs`,
which fail without the fix and pass with it (ablation in the pull request).

- **Final behaviour**: replacing one question of a group is refused with `question_in_group`
  (field `card.replaces`), which tells the node to withdraw the group and ask it again whole (default
  decision). An approved plan is read-only (user decision): `SubmitFeedback` on it creates a request
  that names the plan card and its build (`reply_to` with the `implement-<plan>` request and its tasks):
  «request changes» a new request, «reply» and «question» a message to the orchestrator; the plan stays
  approved and its node goes on cleaning up. A new revision of a document hands back every final
  delivery that carried the old one, with a notice to its node, also a node of another task sharing the
  document (`withdraw_deliveries_behind_their_targets`, the PR sweep extended to documents). A card
  that replaces the current final delivery hands it back as `Withdraw` does
  (`hand_back_replaced_deliveries`, default decision), and `presentation()` refuses a withdrawn delivery.
- **Files**: `crates/domain-rules/src/rules.rs` (interactions, `replaces`, plan reviews, document
  revisions) with its guards in `crates/domain-model/src/checks.rs`, `card_contract.rs`, `decisions.rs`.
- **Tests**: domain tests, one per rule, each with the exact sequence of its finding.

### G7 · GitHub: no closing, merging or reading against a stale picture

**Status**: FIXED (G7, PR #606, commit `eff59c21d`, from `main` at `93dbd23c8`). Each finding below carries its
test and ablation. The race F-GH-1 describes in the watcher's round was already closed on `main` by #590
(`9c599b4dc`), which reads the domain again after each PR's GitHub read; its test pins that. What still broke
the user's decision of 2026-11-22 was the hourly sweep, which closed again a PR the user reopened.

Issue: #524 · Severity: S2 · Findings: F-GH-1, F-GH-7, F-GH-8, F-GH-9 · Depends on: none.

- **Expected behaviour**: the PR watcher re-reads the domain before closing and never closes a PR that
  has a live owner again; the PR of a cancelled task is closed once and, if the user reopens it, handed
  to the user as an open PR (user decision). A merge blocked by a required review waits for that review
  instead of handing the task back and voiding the user's acceptance (unless the user's acceptance covers a review GitHub lets their account merge past). GitHub's API limit never raises a
  card (watcher and merger). The merger does not re-read GitHub on every domain commit for a PR closed
  outside Alondra or with a new head.
- **Files**: `crates/engine-github/src/domain_github.rs`, `domain_merges.rs`, `open_pr_sweep.rs`,
  `github_world.rs`.
- **Tests**: engine tests with the `GitHub` double: reopen the task between the watcher's snapshot and
  its close; a merge answered «review required»; rate-limit answers on the watcher and merger paths.

### G8 · One owner per host, and provider facts in order

Issue: #525 · Severity: S2 · Findings: F-ENGINE-12, F-PROV-1 · Hypothesis to confirm or
refute with a test: H-ENGINE-8 · Depends on: coordination with the Codex recovery work (phase 2) (`take_host`).
**Status**: F-ENGINE-12 and F-PROV-1 FIXED in #613; H-ENGINE-8 stays a hypothesis (see its entry). Both
findings were reproduced on `main` (`e1d5ec2aa`) by their new tests, failing, before the fix. Coordination: the
Codex recovery work (phase 2) had nothing on `main` and its pending changes touch the owner's handoff and the
Codex host's exit, not `take_host` or the adoption; this fix keeps `take_host` as it was and puts the exclusion in
`adopt_for_transition`, so the two do not overlap.

- **Expected behaviour**: the adoption after a model transition waits its turn and never takes a host
  a resume is taking; a stale take never reaches `lost()` or ends the other owner's host. A usage
  reading measured before a limit rejection never erases it: readings compare measurement time, and
  the probe fence covers `account_usage`.
- **Files**: `crates/engine-sdk/src/sdk_owner.rs` (`take_host`), the model-transition adoption,
  `crates/core/src/usage.rs`, `crates/daemon-engine/src/usage_probe.rs`, the `RecordAccountUsage` rule.
- **Tests**: an engine test with barriers that interleaves a resume and an adoption of the same host;
  a usage test applying a reading measured before a rejection after it.
- **Final behaviour**: `adopt_for_transition` takes the task's `TakeoverTurn`, looks again whether an owner of this
  daemon holds the host (`owned_now`) and, only if none does, takes it and adds its owner before letting the turn go;
  it returns whether an owner now carries the host. A retake under way therefore finishes first and the change goes
  on with the owner it left. `usage::record` keeps every window measured after the reading it applies: a reading
  never replaces a newer window of the same dimension, and a complete reading only removes windows measured before
  it. The probe fence does not cover `account_usage`: with readings ordered by measurement time a probe that
  overlaps a limit no longer needs to be repeated, and a fence on usage would repeat every probe that overlaps any
  turn's usage event.

### G9 · Terminal client and local pairing recover by themselves

**Status**: FIXED (issue #526). Each finding below carries its test and ablation. One part differs from the
expected fix written here: over the direct HTTP path only a refusal the Mac seals to the device counts as the
Mac's (F-CLIENTS-R2), because a bare HTTP status can come from whoever answers on that address.

Issue: #526 · Severity: S2 · Findings: F-CLIENTS-R1, F-CLIENTS-R2, F-CLIENTS-R3,
F-CLIENTS-R4, F-SERVER-D4 · Depends on: none.

- **Expected behaviour**: the TUI's automatic restart keeps unconfirmed replies and resends them; a
  manual quit with replies still sending asks first (default decision). On the direct HTTP path a
  refusal from the Mac is reported as a refusal, not as «cut halfway». A late home never replaces a
  newer one. A terminal whose local device was removed pairs again once and says so; the Mac's own
  terminal cannot be revoked (default decisions).
- **Files**: `crates/cli-tui` (optimistic replies, restart), `crates/client-transport/src/direct_client.rs`,
  `local.rs`, `crates/cli` (device commands), `crates/daemon-server/src/auth.rs`.
- **Tests**: TUI state tests with transport doubles; a direct-client test with a refused response; a
  home ordering test.
- **Final behaviour**: the restart hands every Mac's unconfirmed answers to the new process in the restore
  file (`Restore::unconfirmed`), which sends them again at once with their own `command_id` and keeps their
  cards out (an answer carrying a secret is left out of the file, and its card shows again unless the daemon applied it); quitting by hand with answers on their way asks «Answers still on their way» first, and a second
  quit, or «quit anyway», quits. The Mac seals to the device the refusals it can prove (`busy`, `expired` for
  an envelope the device signed that arrived late, `idempotency_conflict`, `rejected`) and the terminal reads
  them over HTTP as it reads them over iroh; a bare status stays «no answer». Every request for the screen's
  view takes a ticket and an answer to an older request than the last one taken is dropped, `Ok` or `Err`;
  a view asked for before the daemon confirmed an answer cannot bring its card back. «device not paired»
  pairs the terminal again once per process and the TUI says so once. The device list leaves out this
  Mac's own terminal and `DELETE /devices/{id}` refuses it with `own_terminal`.

### G10 · Apple apps: optimistic actions and per-Mac state

**Status**: FIXED (issue #527). Each finding below carries its test and ablation. Two parts differ from the
expected fix written here: the iPhone queue half of F-CLIENTS-A5 was already fixed on `main` by `77d49758b`
(#533), so only the Mac sidebar changed; and a push wakes the answers kept for every paired Mac, since the
push callback does not say which Mac it came from (F-CLIENTS-A1).

Issue: #527 · Severity: S2 · Findings: F-CLIENTS-A1, F-CLIENTS-A2, F-CLIENTS-A3,
F-CLIENTS-A4, F-CLIENTS-A5 · Depends on: none · Related: issue #386.

- **Expected behaviour**: a reply given from a notification that did not reach its Mac is delivered in
  the background through that Mac's connection as soon as it answers, selected or not (default
  decision). Tasks and task detail on iPhone get the 30-second notice the queue and the Mac have. QR
  pairing refreshes its access token while waiting for approval and retries transient failures like
  direct pairing. Switching Macs marks the previous Mac as not connected in the Live Activity, so its
  frozen numbers never cover newer sealed reports. A failed reply preparation emits `.settled`.
- **Files**: `apple/Data` (Sync, Transport, Pairing, LiveActivity, Notifications), `apple/Features/Sources`
  (ActionFeature, Tasks).
- **Tests**: Swift tests with transport and clock doubles, one per finding.
- **Final behaviour**: an answer `sendNow` keeps for later starts its own background delivery at once
  (`ViewActionSender.startDelivery(_, failedSince:)`), which waits its turn and goes as soon as anything wakes
  it, whether or not a screen of that Mac is open; a push wakes every paired Mac's sender
  (`AccountSession.macReached`). Tasks, the task detail and Scheduled tasks start a 30-second confirmation
  timer per sent action: when it runs out the hidden row or button shows again, the toast says what has
  not reached the Mac and why, from the app's single connection state (`LateNotice`, cause first so a long name
  never hides it: «No internet: still sending “Cancel Task”.», «Connecting to your Mac: still sending…», or
  «Your Mac hasn’t confirmed it yet: still sending…» when it is connected), and the delivery goes on; a late confirmation
  hides it again. The card queue's 30-second notice on iPhone says the same. Every failed delivery try logs
  its cause (error kind and code, never what was written) in the app log the app report reads
  (`answer-delivery`). A message to a task's node shows nothing while it is retried, by the user's decision
  of 24 Nov 2026: the field clears once the message is saved on the phone, and only a real failure brings
  the text back with why. QR pairing
  asks the account for the access token on every request (`PairingAuthorization.bearer`), tells it when the
  relay refused one, and the approval poll waits and asks again after a cut, a 401, 408, 429 or 5xx until
  the QR expires. The Live Activity treats a report from one Mac as the end of the previous one being
  followed: its numbers keep the time they were loaded and a newer sealed report replaces them. A request
  that could not be prepared on this device emits `.settled(applied: false)` before `.undelivered`: the Mac
  sidebar stops counting it as sending, keeps the card out until the daemon's next sidebar as it does for
  any answer that did not go through, shows the reason on the card, and never says the Mac did not confirm
  it.

### G11 · Devices, relay and self-update

**Status**: FIXED (issue #528) for F-SERVER-D1, F-SERVER-D5, F-SERVER-D7, F-SERVER-R4 and F-SERVER-R6, each with its
test and ablation below, validated in #628. F-SERVER-R5, about web sessions, left with the code that holds
them. One part differs from the expected fix written here: an enrolment without a settling answer is sent again
with the same device ID instead of being deleted first, because a signed DELETE marks the ID revoked at the relay
for good, while a repeated POST of the same device, key, owner and Mac is answered as the enrolment it already has.

Issue: #528 · Severity: S2/S3 · Findings: F-SERVER-D1, F-SERVER-D5, F-SERVER-D7,
F-SERVER-R4, F-SERVER-R6 · Depends on: none.

- **Expected behaviour**: a transient failure on the first relay enrolment is retried or compensated,
  and anything left unresolved shows «pair again» (default decision). A direct request from an id that
  cannot be approved never reaches the user as an approvable card. A failed `brew upgrade` is retried
  3 times with a growing wait, then waits for the next version (default decision). A failed Live
  Activity prune after a revocation is retried. A crash between `take` and send never blocks the next
  start for hours.
- **Files**: `crates/daemon-support` (devices, pairing, self-update), `crates/relay` (activity,
  devices).
- **Tests**: relay and daemon-support tests with injected failures at each step.
- **Final behaviour**: a `pending` enrolment of a still approved device is sent again on the next round until the
  relay answers; a 409 or 400 from the relay leaves it `refused`, never sent again, and the device list says «the
  relay refused it: pair it again from the device» (`relay_refused` in `GET /devices`). A direct pairing request
  from an ID this Mac revoked, or that it holds with other keys, is refused at `start` (`pairing_denied` /
  `pairing_conflict`) and never listed; one that becomes so while it waits ends `denied` when approved. A failed
  `brew upgrade` is tried again 30 min, 2 h and 8 h later, then waits for the next version, and `alondra doctor`
  says which. The relay forgets revoked reports at start and on every one-minute round, and a start it recorded
  but stopped before APNs answered counts as never sent when it opens its file.

### G12 · The architecture docs match the code

Issue: #529 · Severity: S3 · Findings: F-ENGINE-5, F-ENGINE-11, the differences listed at the
end of the lifecycle area, and the gaps of `crates/machine-model` · Depends on: G2, G4 and G5 (it
documents their final behaviour).

- **Expected behaviour**: `docs/architecture/task-states.md` describes the timers that exist (and
  only those), places `Situation` where it lives, includes `Replan` in the obligation table, and stops
  claiming «no known gaps» for the model test; the hook transport's docs describe only reachable
  states; the model test covers interruptions, reopening and Codex, or lists them as gaps.
- **Files**: `docs/architecture/task-states.md`, the hook transport docs, `crates/machine-model`.
- **Status: fixed** in #624, checked against `main` at `b479c4f7c`, after G2 (#552), G4 (#556) and G5 (#553).
  `task-states.md` lists the two deadlines of `obligation_policy` and every engine timer outside it with why it
  is not there (F-ENGINE-5), places `Situation` in `crates/domain-model/src/situation.rs` with its real
  precedence, adds `Replan` and `obligation_of` to the obligation table, states rules 3 and 4 as the code holds
  them, and lists what the model test does not drive (interruptions, reopening, Codex and the rest of
  M-LIFE-14) instead of «no known gaps». The hook transport's unreachable held messages and capped-turn card are
  removed from the code and the comments say where a capped node goes (F-ENGINE-11). Evidence: review against
  the code at `b479c4f7c` (each item in [Docs that differ from the code](#docs-that-differ-from-the-code) says
  what changed), and the Bazel build and tests of the changed crates.

## Referred to the tasks that own them

These findings fall inside another task's scope. The evidence is handed to that task; no
parallel fix is planned here.

| Finding | Owner | New evidence for the owner? |
|---|---|---|
| F-PROV-2 · reconciling an order the host never had, past its deadline, destroys the socket | the Codex recovery work (phase 2), point 8 | Yes: the exact path and the false «host lost» card |
| F-PROV-4 · a continued host refuses `start` without a typed code | the Codex recovery work (phase 2), point 7 | No |
| F-PROV-3 · Claude's checkpoint carries a dead host's open decisions and calls; at 64 a new decision is dropped | issue #328 and the stalled-node recovery work (phase 3) | Yes: the sets `forget_ended_host` keeps and the silent drop at the cap. Since #537 the `pr_commands` set is gone (read and dropped from older checkpoints); `pr_close_commands` and `asked` remain |
| H-LIFE-1 · a repeated `TurnStarted` after its `TurnEnded` reopens the turn | the stalled-node recovery work | Yes: the sequence and the guard that swallows the end |
| F-ENGINE-5 (part) · `opening_deadline` decides a host replacement outside the obligation policy | the stalled-node recovery work | Yes. Since #541 (at `68770a298`) it is a constant of its own, `OPENING_TIMEOUT` = 120 s (`crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT`), no longer `io_timeout_seconds`, and past it the owner first reads what the host already wrote (`release_host`). Still outside `obligation_policy`; since G12 `task-states.md` lists it as an exception owned by that work |
| M-ORCH-6, H-ORCH-3 · the orchestrator's `Answer` deadline | the stalled-node recovery work (phase 4, `AnswerSkipped`) | Yes: #516 already removed that deadline (at `68770a298`); what the orchestrator owes is settled only after a turn of it ends handled (M-ORCH-5), so while it cannot end one (F-ORCH-3) nothing settles a node's question or a stopped node's case |
| H-PROV-2 · an input "offered" to Codex is only queued in the host | the provider adapters work (phase 3), point 10 | No |
| F-PROV-1 (variant) · usage readings an ended host's journal kept are committed on adoption with the commit time, so an old one can overwrite a newer reading | the provider adapters work: the host stamps each journal event with its time and the Claude and Codex adapters read it | Yes: `OrderedObservation` carries no event time; `store-sqlite/src/owner.rs` records `ObservedFact::Usage` with `at = now`. Referred by the user on 2026-11-24 |
| H-GH-1, H-GH-2 · identity of moved pull requests | the stable pull request identity work | See the hypotheses in the GH area. #537 touches neither (`RegisterPr` and `ObservePrState` are unchanged at `68770a298`) |
| H-GH-6 · a branch PR noted for a task and registered meanwhile by another live task blocks that task's final delivery for good | the stable pull request identity work | Yes, new at `68770a298` (see the hypothesis in the GH area) |
| #537 · a PR enters a task only through `register_pr` or GitHub's open PR of one of its worktree branches at a final delivery | the stable pull request identity work | Yes: a PR the node opens from a checkout that is not one of its task's worktrees and does not register is never known to Alondra, and nothing asks about it any more (`AskToRegisterPr` is inert, `crates/domain-rules/src/rules.rs::apply` at `68770a298`); before, the output of `gh pr create` noted it or asked the node. A design choice of #537, listed so the identity work weighs it |
| F-STORE-2 (part) · `--preflight` does not exercise the JSON state files startup needs | the tests-by-layer work (host model), point 30 (binary smoke test) | Yes: the list of files startup refuses on |

F-ENGINE-12 (two owners take the same host) is fixed in group G8 (#613) without changing `take_host`, the
function the Codex recovery work (phase 2) changes: the exclusion lives in `adopt_for_transition`.

## Product decisions

Decided by the user on 2026-11-22, on cards of this audit:

| Question | Decision |
|---|---|
| May Alondra delete, after 30 days, files of its `files/` folder that it did not create? (PR #503 deletes every top-level entry outside its known folders) | **Delete only inside its known folders** (tasks, results, uploads, images, documents). Anything else is listed in the retention report and never touched. |
| What do «request changes» or «reply» do on a plan already approved? (F-CARDS-3) | **An approved plan is read-only.** «Request changes» becomes a new request; «reply» reaches the orchestrator as a note on the build in progress, without stopping it. |
| If the user reopens on GitHub the pull request of a cancelled task, does Alondra close it again? (F-GH-1, open PR sweep) | **Close it once, then hand it to the user.** Alondra closes the PR once when the task is cancelled; if the user reopens it, Alondra respects that and shows it as an open PR for the user to decide. |
| Should Alondra learn the other volumes builds write to and watch them? (F-ENGINE-9, decided 2026-11-23) | **No: it watches only the Mac's own disk**, its system and data volume, the one that can stop nodes. Learning build volumes, the reservations on them, their states and their files are removed; there is no rule to forget a volume because none is learned. |
| Who closes a request whose tasks all ended, if the orchestrator does not? (F-CARDS-1, issue #353) | **Remind the orchestrator up to twice, then Alondra closes it** with its own «Done» card, without the orchestrator's summary. |

Defaults applied from rules the user has already set (optimistic UI with a notice after 30 s; no
technical cards for the user; a task only waits for capacity or the user; every request ends
with an outcome card; several Macs per client). Each can be changed in the review of this file:

| Finding | Default |
|---|---|
| F-LIFE-1 · where the wait for other tasks lives | In the lifecycle aggregate, as the single source: `AwaitingTasks`, recorded with `WaitsForTasks`/`TasksLanded` (the user confirmed it on 2026-11-23). |
| F-LIFE-2 · reopening a task whose SDK node the user kept open | Reopen without a node; the gate starts a new SDK execution that resumes the saved session. |
| F-CARDS-2 · replacing one question of a group | Refused: the node replaces the whole group with another group. |
| F-CARDS-5 · replacing the current final delivery with a card that is not a final delivery | Same effects as `withdraw`: the task goes back to in progress (while #317 keeps clarifications). |
| F-GH-5 · post-merge work and an idle node | Enforce the documented rule: after the merge, a turn that ends with nothing running and without declaring the work again ends the post-merge work. |
| Cancelling while `gh pr merge` runs | Accept the cancellation and say on its outcome that the merge was already in progress. |
| F-ORCH-1 · a batch cut by a daemon restart | Alondra resumes alone: confirmed effects are handed off, a batch with no effect is offered again, and an uncertain operation goes to the next batch as evidence. No card for the user. |
| F-ORCH-2 · reminders of a replan the orchestrator does not decide | Remind only on rests caused by other work; after K reminders the task shows the factual state «waiting for a decision of the orchestrator» and no more batches until something changes. |
| F-PROV-1 · a usage reading and a limit rejection disagree | The latest measurement wins, by measurement time (not arrival time). |
| F-PROV-2 · an expired order the host never had | Typed `expired` rejection; the input goes back to the queue without a card. |
| Engine deadlines outside `obligation_policy` (F-ENGINE-5, F-ENGINE-1) | `opening_deadline` moves into the policy, with measure and reason; `SILENT_HOSTS` stays in `sdk_owner.rs` as a documented exception, because it counts ended hosts and is not a time a step may take; `UNOWNED_TAKE_EVERY` stayed a cadence until the stalled-node recovery work (phase 3) removed it; `IN_FLIGHT` stops deciding slots and only feeds the memory estimate. |
| F-ENGINE-3 · pause of a queued task | A domain fact, like node pauses; cancelling the task clears it. |
| Historical account moves left in `Admitted` (M-ENGINE-6) | Closed as `Undone` in a migration instead of retrying `finish` every 10 s. |
| F-STORE-1 · `--test-service-push` while the daemon runs | Sent by the live daemon through its API. |
| F-STORE-3 · manual retry of an orchestrator message older than 24 h | Refused with a clear message instead of «retryable». |
| F-SERVER-D1 · ambiguous first relay enrolment | Retry the safe failures, compensate the ambiguous ones (delete, then retry with the same id); whatever stays unresolved shows «pair again» on the device list and the phone. |
| F-SERVER-D4 · revoking the Mac's own terminal | Not allowed (it protects nothing: local clients already use the loopback path). |
| F-SERVER-D7 · self-update retries | 3 retries per version with a growing wait, then stop until the next version, shown in the status. |
| Relay: a Mac that stops reporting `active` | A report older than `STALE_AFTER_MS` no longer starts or rotates the Live Activity; it is still shown as stale, with no new alerts. |
| Relay: invitation token lost on an idempotent retry | The interface offers «reissue» on that error; the secret is never stored. |
| D-R1 · quitting the TUI with unconfirmed replies | Ask for confirmation on a manual quit; on the automatic restart, keep them on disk and resend them. |
| D-R2 · safe retries of MCP mutations without a card | A stable key from the arguments' digest and the task, for the kinds the daemon lists as naturally idempotent. |
| D-R3 · a local terminal removed by hand | Pair it again once and say so. |
| D-A1 · switching to a Mac that does not answer | Always switch and show that Mac's connection state (with its saved home, issue #386). |
| D-A2 · saved notification replies for a Mac that is not selected | Delivered in the background through that Mac's connection as soon as it answers. |
| D-A3 · Tasks after 30 s without confirmation | The row or button comes back with the notice, like the queue and the Mac. |

## Task and node lifecycle (`LIFE`)

Scope: the task lifecycle aggregate and the node it runs on, and everything the visible state derives from them. Real paths (the the Bazel layers work phases moved files): the aggregate is in `crates/domain/src/lifecycle*.rs`; the bridge to the rest of the domain is `crates/domain-model/src/lifecycle.rs`; `Situation` is in `crates/domain-model/src/situation.rs` (not in `crates/core`, as the doc says); the inherited "node state" lives in `crates/core/src/{states.rs,tasks.rs,tasks/derive.rs}` and is used in memory by `crates/daemon-engine/src/live.rs`. Audited commit: `1567967b9`. Read-only audit: no build or test was run.

### M-LIFE-1 · `TaskLifecycle`

```toml state-machine
id = "M-LIFE-1"
code = ["crates/domain/src/lifecycle.rs::TaskLifecycle", "crates/domain/src/lifecycle/commands.rs::transition", "crates/domain/src/lifecycle/observations.rs::runtime_fact", "crates/domain/src/lifecycle.rs::advanced", "crates/domain/src/lifecycle.rs::CallbackState", "crates/domain/src/lifecycle.rs::State", "crates/domain/src/lifecycle.rs::TaskPhase"]
truth = ["sqlite:lifecycle_events", "sqlite:lifecycle_summaries", "sqlite:lifecycle_cards", "sqlite:lifecycle_tasks", "sqlite:task_user_inputs"]
states = "crates/domain/src/lifecycle.rs::TaskPhase"
variants = ["Unstarted", "InProgress", "Delivered", "Finishing", "Completed", "Cancelled"]
terminals = ["Completed", "Cancelled"]
initial = ["Unstarted", "InProgress"]
transitions = ["Unstarted -> InProgress", "Unstarted -> Finishing", "InProgress -> Delivered", "InProgress -> Finishing", "Delivered -> InProgress", "Delivered -> Finishing", "Delivered -> Completed", "Finishing -> Completed", "Finishing -> Cancelled", "Completed -> InProgress", "Cancelled -> InProgress", "Completed -> Delivered", "Cancelled -> Delivered"]
```

- **Kind**: explicit, composite. **Defined in**: `crates/domain/src/lifecycle.rs::Finishing` (`Progress`, `DeliveryGate`, `Delivered`, `Finishing`, `State`, `TaskLifecycle`); transitions in `crates/domain/src/lifecycle/commands.rs::transition` (`transition`) and `crates/domain/src/lifecycle/observations.rs::runtime_fact` (`runtime_fact`); `advanced` in `crates/domain/src/lifecycle.rs::advanced` (copies, applies, bumps the revision, sets `owed_since`).
- **Source of truth**: the task journal, persisted in `lifecycle_events` (`crates/store/src/schema.sql::lifecycle_events`). In memory it is `DomainState.lifecycle_journal: Journals` (`crates/domain-model/src/journal.rs::Journals`): the records of a task that is not done or cancelled are resident, those of a done or cancelled task are released and only their count stays (M-LIFE-20). The aggregate is rebuilt by replay (`crates/domain-model/src/lifecycle.rs::lifecycle_of`, `lifecycle_of`) and cached in `DomainState.lifecycles` (Arc; used only if `revision+1` equals the records of the journal). A released journal's kept lifecycle is used without reading its records, when its revision agrees with the count.
- **Copies and derivatives**: projections the store writes: `lifecycle_tasks.revision`, `lifecycle_current_execution`, `lifecycle_cards`, `lifecycle_dependencies`, `lifecycle_delivery` (`crates/store/src/persistence.rs::look_up`). Copies in the `tasks` row (see M-LIFE-6).
- **States** (`State`):

| State | Content | Notes |
|---|---|---|
| `Unstarted{input, remaining}` | no execution | |
| `AwaitingTasks{tasks≠∅, start}` | no execution; `start` is `First{input, remaining}` (phase `Unstarted`) or `Again{stage, input, remaining}` (phase `InProgress`) | the wait of a task no execution runs for the tasks it may not start before; owes `Tasks` (or the plan review's `Answer`); `Admit` refuses it with `AwaitsTasks` (F-LIFE-1) |
| `InProgress(Queued{stage,input,remaining})` | no execution | |
| `InProgress(Executing{stage, ActiveExecution})` | execution present, `Available` or `Reserved+Launching` | `ActiveExecution::new` rejects `Resting` (`crates/domain/src/lifecycle.rs::ActiveExecution`) |
| `InProgress(Waiting{stage, Decisions≠∅, Session})` | non-empty cards by kind (`Decisions`) | |
| `InProgress(Dependency{stage, tasks≠∅, decisions, Session})` | | with `Session::Absent`: an `AwaitingTasks` task asked a card. With an execution: **unreachable in production**, no record makes a running task wait for its dependencies |
| `Delivered{delivery, gate, decisions, Session, worked_since}` | `gate ∈ {Review, Blocked, AwaitingMerge, Accepted}`; `worked_since` is false at `Present` and becomes true when a turn starts while delivered (`crates/domain/src/lifecycle/commands.rs::transition`), and `HandBack`/`Reopen` copy it | `Blocked` and `AwaitingMerge` are **unreachable in production** (no `BlockDelivery` record, no `Accept{merge:Some}`). `worked_since` is not a record of its own: replay of `TurnStarted` rebuilds it |
| `Finishing{intent, remaining≠∅, Session}` | drain obligations | |
| `Completed` / `Cancelled` | terminal | |

- **Composite state**: `State × Execution (M-LIFE-2) × plan_reviews × post_merge × doubts/settled × empty_turns/woken × recoveries/ending/replacing`. The fields outside `state` (`plan_reviews`, `post_merge`, `doubts`, `settled`, `cancelled_through_generation`) survive `Reopen`.
- **Events** (`Event`, `crates/domain/src/lifecycle.rs::Event`): Admit, Runtime{stamp,cursor,fact}, Ask, Answer, Decide, MoveCard, KeepQuestion, PlanApproved, HostReleased, HostRetaken, CommandsStopped{at, commands}, BlockDelivery, DeliveryUnblocked, Present, Accept, MergeObserved, HandBack, WaitForDependencies, Tell, DependenciesResolved, DependenciesLanded, Pause, Resume, EndPause, RecoveryEnded, Finish, WorkMerged, DrainObserved, PostMergeDeclared, PostMergeEnded, RetireReleasedExecution, ExecutionReleased, ExecutionLeftForReview, Reopen, HoldForPlanReview, PlanReviewSettled, DoubtHandoff, ResendUntaken, ResendDoubtful, SettleHandoff, Discard, AwaitEnded, Unfinished, RequestControl, Compact, EvidenceUnapplied, Contradicted.
- **Events produced by `domain-model`** (mapping `event()`, `crates/domain-model/src/lifecycle.rs::event`): all except `Ask`, `PlanApproved`, `BlockDelivery`, `DeliveryUnblocked`, `MergeObserved`, `Accept{merge:Some}`, `DependenciesResolved`, `RetireReleasedExecution`, and the facts `ConnectionLost`, `ResourceReleased`, `Notification`, `EffectAccepted`, `EffectObserved` (checked with `rg`: 0 occurrences in `domain-model/src/{lifecycle.rs,rules.rs,rules/}`). These are aggregate branches that only its own tests exercise.
- **`Compact` since #507** (at `3fc0370ea`): no command writes a new `Compacted` record any more
  (`Command::CompactConversation`, its guard and the idle-compaction loop were removed). The record and its event stay
  so older journals replay: `LifecycleRecord::Compacted` (`crates/domain-model/src/lifecycle.rs::LifecycleRecord`) still maps to
  `Event::Compact` (`crates/domain-model/src/lifecycle.rs`) and introduces the input `/compact` (`crates/domain-model/src/lifecycle.rs`); the aggregate branch is unchanged
  (`crates/domain/src/lifecycle/commands.rs::transition`: only `Waiting` or `Delivered`, resource `Available`, resting, no
  `Pause` card). A `Compacted` committed by an older release whose input was still pending keeps its staged dispatch
  (`crates/store-sqlite/src/repository.rs::save_changes`), so that one input still reaches the host after the upgrade: an ordinary
  turn, no invalid state.
- **Allowed transitions (essential)**:

| From | Event [guard] | To / effect |
|---|---|---|
| Unstarted, Queued | WaitForDependencies (record `WaitsForTasks`) | AwaitingTasks{tasks, start} |
| AwaitingTasks, Dependency | WaitForDependencies [another set] | the same state with the new set |
| AwaitingTasks | DependenciesLanded (record `TasksLanded`) | Unstarted/Queued as `start` says |
| Dependency{Absent} | DependenciesLanded | Queued, or Waiting with its cards |
| AwaitingTasks | Ask, Pause | Dependency{Absent} with the card |
| Unstarted, Queued, Delivered{Absent, gate≠Blocked}, Waiting{Absent, only Unheard/Recovery} | Admit [no `plan_reviews`, no pause] | Executing{Reserved, Launching(input)} (Delivered stays `Delivered` with a session); `generation+1` |
| any state with a current execution | Runtime [stamp == current, cursor == current+1] | depends on the fact (M-LIFE-2) |
| Unstarted/Queued/Executing/Waiting/Dependency/Delivered | Pause [owner≠Gate, no other pause], Ask, DoubtHandoff | Waiting (or the same Delivered/Dependency with the card added) |
| Waiting/Dependency/Delivered | Answer/Resume/EndPause/Decide [card exists, right kind] | removes the card; if none are left: Queued/Executing (`ActiveExecution::new`) |
| Executing/Waiting/Dependency | Present [a task in stages: the delivery guard of M-LIFE-17 admits it, checked by `DomainState::decide` on every path] | Delivered{Review} (Waiting drops the orchestrator's cards) |
| Delivered{Review} | Accept{merge:None} | Delivered{Accepted} |
| Delivered{Review} | HandBack | Executing/Waiting/Queued with stage ChangesRequested |
| not terminal and not Finishing | Finish [Complete: gate Accepted, no cards except Recovery, no pending inputs] | Finishing{Cleanup + PostMerge + Execution + Work + Callback + Effects + Merge} |
| not Finishing and not terminal | WorkMerged [no declared work after the merge; no turn starting or running unless a pause holds it] | Finishing{Complete}: as Finish, whatever the delivery gate, cards or inputs; `rules/merged_work.rs` decides when it may be recorded (M-LIFE-10) |
| Finishing | DrainObserved [obligation present] | removes it; the last one → Completed/Cancelled (`cancelled_through_generation = generation`) |
| Completed/Cancelled | Reopen | Queued{Implement} |
| Completed/Cancelled | `AdoptOpenPr` (system) [its PR is open again, no live task has the branch, inherited by a continuation included, and no live task continues it] | Reopen and, in the same command, the PR is delivered again (`settle_open_pr`): Delivered{Review} for the user (`crates/domain-rules/src/rules.rs::apply`); a task in stages only when the delivery guard admits it, held or handed to a validator otherwise (M-LIFE-17) |
| Delivered with no declared post-merge work and `worked_since` false, execution `OwnWork`/`Continuation` | HostReleased (`can_release_host` admits it through `crates/domain/src/lifecycle.rs::leaves_work_running_after_delivery`) | the host is released and the execution's activity becomes `Resting` (`crates/domain/src/lifecycle/commands.rs::transition`): what the node left running ended with the host. `crates/domain/src/lifecycle/obligation.rs::delivered_owes` no longer wakes a delivered task on `Continuation` unless post-merge work is declared or its inbox holds input, so `wake_command` has nothing to wake |
| any state | CommandsStopped (record `CommandsStopped{at: FinalResult\|Close, commands}`, command `RecordCommandsStopped`, system only) | unchanged: the task's history keeps the command lines of what the host ran in process groups of their own when it was ended at the final result or at the close of the session (`crates/domain/src/lifecycle/commands.rs::transition`; `keeps_wake` keeps the wake count) |
| Executing/Waiting/Dependency/Delivered with an execution | ExecutionReleased / ExecutionLeftForReview [no work, callbacks or effects] | Session::Absent with what was not consumed |
| any state with an execution | EvidenceUnapplied (record `EvidenceUnapplied`, command `RecordUnappliedEvidence`, Alondra only) | unchanged: what the provider reported and Alondra could not apply is kept as evidence (M-LIFE-4) |
| a state with an execution, not Finishing, the contradiction holds | Contradicted{contradiction, recovery} [`recovery` is the one the count gives, else `CorrelationMismatch`] | `recoveries+1`; `CloseTurn`/`OpenCase` end the open turn with the turn end recorded right after; `ReplaceHost` sets `replacing` until the host ends (M-LIFE-4) |

- **Rejected**: every `Err(Refusal::…)` is typed; `apply` leaves the aggregate untouched (`crates/domain-model/src/lifecycle.rs::record_turn_boundary`). In `domain-model` a refusal becomes a `DomainError` (`refused`, `crates/domain-model/src/lifecycle.rs::refused`) and aborts the whole command. Facts on terminal states: `runtime_fact` returns `StaleExecution` because there is no session (`crates/domain/src/lifecycle/observations.rs::runtime_fact`). In `Finishing`, every fact other than `HostEnded/HostStopped/TakenOver/TakeoverUnanswered` is taken "unchanged" (only the cursor advances, `crates/domain/src/lifecycle/observations.rs::runtime_fact`).
- **Terminals**: `Completed`/`Cancelled`. Only `Reopen` reopens them, and only two explicit commands emit it (`Command::ReopenTask`, `crates/domain-rules/src/rules.rs::apply`; adoption of the PR of a closed task, `crates/domain-rules/src/rules.rs::apply`). No late provider fact or answer reopens them: without a session `runtime_fact` refuses and `answer()` refuses (`crates/domain/src/lifecycle/commands.rs::answer`). Since G2 (#552) `ReopenTask` never re-admits the old node: the reopened task has no node and no execution, and its next SDK execution comes from the gate. A task that a task not yet finished continues gets no new agent at all: `AssignTask`, `StartTask`, `ReopenTask`, `AdoptOpenPr`, the user's feedback on its cards, `AdmitExecution` of another node and `admit_node` are refused with `task_continued` (`not_continued`, `checks/open_pr.rs`).
- **Invariants**: enforced by type: `Decisions` non-empty, `NonEmpty` in dependencies and drain, `Several` in `LiveState`, `ActiveExecution` (not `Resting`), `TaskLifecycle` without `Clone`/`Deserialize` (`compile_fail` doctest). Only assumed: that `Executing` never ends up with `Activity::Resting` (imposed by the `runtime_fact` paths and `ActiveExecution::new`, not by the type; `Tell` on `Executing` mutates `execution.0` without revalidating, `crates/domain/src/lifecycle/commands.rs::transition`).
- **Persistence and restart**: the journal is the truth; after a restart `load_journal` rebuilds, validates each task with `agrees` (`crates/domain-model/src/lifecycle.rs::agrees`), and loading fails if a row does not match. Once loaded, the records of every done or cancelled task are released (`crates/store-sqlite/src/repository.rs::load`); a command that adds a record to one (`Reopen`) reads them back first (M-LIFE-20). The aggregate's cursor is recomputed on replay (`event()` always uses `current cursor + 1`, `crates/domain-model/src/lifecycle.rs::event`): the domain journal stores neither the provider's cursor nor its stamp; deduplication of repeated facts lives upstream (cursor of `provider_observations`, see M-STORE-5) and in `turn_end_recorded` for turn ends.
- **Concurrency**: the aggregate is pure; only `DomainState::decide` mutates it, inside a command, and the store serializes commands (out of scope, see STORE).

### M-LIFE-2 · Execution (`Execution`)

```toml state-machine
id = "M-LIFE-2"
code = ["crates/domain/src/lifecycle.rs::Execution", "crates/domain/src/lifecycle.rs::queue_input", "crates/domain/src/lifecycle/observations.rs::runtime_fact"]
truth = ["derived", "sqlite:lifecycle_current_execution", "sqlite:lifecycle_execution_bindings", "sqlite:lifecycle_executions"]
```

- **Kind**: explicit, product. **Defined in**: `crates/domain-model/src/lifecycle.rs::journal_writes_after`; mutations in `observations.rs` and helpers `queue_input`, `add/remove_callback_wake`, `replace_handoff` (`crates/domain/src/lifecycle.rs::queue_input`, `crates/domain/src/lifecycle/commands.rs::replace_handoff`).
- **Components**: `Activity ∈ {Launching(input), InputPending(input), Turn{id, work, continuations, taken, stop}, OwnWork{work≠∅, continuations}, Continuation(wakes≠∅), Awaiting(Await), Resting}` × `ResourceEvidence ∈ {Reserved, Available, ObservationPending, Released}` × `Takeover ∈ {None, Pending, Unanswered}` × `host_released` × `callbacks: Vec<CallbackState{AwaitingAnswer, Answered, Decided}>` × `effects` × `inbox` × `held` × `cursor`.
- **Facts** (`RuntimeFact`, `crates/domain/src/lifecycle.rs::RuntimeFact`) and key effects:

| Activity | Fact [guard] | Result |
|---|---|---|
| Launching (Reserved) | ResourceAvailable / any live-session fact | InputPending, Available |
| InputPending(i) | TurnStarted{Input(i)} | Turn |
| any ≠ Turn(id) | unexpected TurnStarted | `provider_turn_started`: opens Turn, the expected input goes back to the queue; `unprompted` drops Unheard cards |
| Turn(id) | TurnStarted(id) | unchanged (repeated) |
| Turn | WorkStarted | adds work |
| Turn / OwnWork | WorkEnded [it runs it] | removes work, adds a continuation; empty OwnWork → Continuation |
| Turn | TurnEnded | OwnWork / Continuation / Awaiting(await) / Resting; Resting in Executing → wake (≤3 in a row), resume, or Unheard card |
| ≠ Turn | TurnEnded | opens an "unseen" turn and closes it (never refused) |
| Reserved/Available | HostEnded / HostStopped | cuts Turn/OwnWork/Continuation → Resting (or Awaiting(Instruction) if the user stopped it without a pause); callbacks drained. A `HostEnded` with `stalled` (no resume, not forced, the task below `STALL_ATTEMPTS`: `crates/domain-model/src/lifecycle.rs::record_host_ended`) makes its Unheard card the orchestrator's, a stall case, not the user's; a `WorkStarted` of the turn it cut, read late, starts no work (`crates/domain/src/lifecycle/observations.rs::runtime_fact`) |
| Turn{stop:Running} | InterruptAccepted | stop = InterruptAccepted |
| takeover None/Unanswered | TakenOver | Pending; **Pending → `RepeatedTakeover` (refusal)** |
| takeover Pending | TakeoverUnanswered | Unanswered; otherwise `InvalidState` (refusal) |

- **Rejected**: facts with correct stamp and cursor that are refused, contradicting rule 3 of the doc ("a provider fact is never refused"): `Ask` with a reason other than Question/Permission, repeated `TakenOver`, `TakeoverUnanswered` without `Pending`, `ConnectionLost` with resource `Released`, `TurnEnded` with `awaits: Tasks` that includes the task itself, duplicate card in `Waiting` (`DuplicateObligation`). See the last section.
- **Persistence and restart**: inside the journal (M-LIFE-1). `held`, `takeover`, `host_released` are rebuilt by replay. A delivered node's activity after `HostReleased` with work left is `Resting`, also rebuilt by replay.

### M-LIFE-3 · Root turn stop (`TurnStop`)

```toml state-machine
id = "M-LIFE-3"
code = ["crates/domain/src/lifecycle.rs::TurnStop"]
truth = ["derived"]
states = "crates/domain/src/lifecycle.rs::TurnStop"
variants = ["Running", "InterruptAccepted", "ForceRequested"]
```

- **Kind**: explicit. **Defined in**: `crates/domain/src/lifecycle.rs::TurnStop`.
- **Transitions**: `Running → InterruptAccepted` by fact; `InterruptAccepted → ForceRequested` by `RequestControl{ForceStop}` (`crates/domain/src/lifecycle/commands.rs::transition`).
- **Rejected**: `ForceStop` on `Running` → `InvalidState`; repeated → `DuplicateObligation`.
- **Persistence and restart**: lost when the turn ends (it is a field of `Activity::Turn`).

### M-LIFE-4 · Empty-turn counter

```toml state-machine
id = "M-LIFE-4"
code = ["crates/domain/src/lifecycle.rs::wake_with", "crates/domain/src/lifecycle.rs::rest_wakes", "crates/domain/src/lifecycle/contradiction.rs::recovery", "crates/domain/src/lifecycle/contradiction.rs::keeps_recoveries", "crates/domain-model/src/checks/stall.rs::stops_for_the_user", "crates/domain-model/src/lifecycle.rs::wake_text"]
truth = ["derived", "sqlite:task_stalls", "sqlite:disk_room"]
```

- **Kind**: implicit. **Defined in**: `empty_turns: u8`, `woken: Option<InputId>` (`crates/domain/src/lifecycle.rs::of`); rises in `wake_with`, resets in `rest_wakes` except for the `keeps_wake` events (`crates/domain/src/lifecycle.rs::keeps_wake`). Limit `EMPTY_TURN_WAKES = 3`.
- Decides whether an empty turn end wakes the node or opens the orchestrator case (`hands_back_an_empty_turn`, `crates/domain/src/lifecycle.rs::hands_back_an_empty_turn`; `crates/domain-model/src/lifecycle.rs::awaited_by`).
- **Source of truth**: the aggregate alone (rule 4 of the doc holds for the count).
- **What the wake says** comes from the task's state alone, never from what the node wrote (`EmptyTurn`,
  `crates/domain-model/src/lifecycle.rs::empty_turn`): a validator with no result of its open round is told to record them
  (`UnrecordedValidation`), a node with a registered PR it never presented is told to present it (`UnpresentedPr`),
  and a node whose turn ended waiting for tasks nothing holds any more (cancelled, over, or no longer something its
  task waits for, `wait_end_told`, `crates/domain-model/src/lifecycle.rs::stranded`) is told that wait is over and why
  (`WaitEnded`). A turn Claude Code or Codex ends as failed is a stop like an empty turn (`failed_as_stop`): the node
  is woken with its code (`Failed`) and, past the wakes, the orchestrator gets a case. A session whose host ended
  with nothing to resume it, or whose resumed session closed again before it finished a turn, is not woken: its
  end opens the orchestrator's case at once (`SessionEnded`, `again` for the second, `after_merge` quoting the work
  it ran after the merge). Like `UnpresentedPr` and `UnrecordedValidation`, a `WaitEnded`, `Failed` or
  `SessionEnded` without `after_merge` stop counts toward `STALL_ATTEMPTS`
  (`crates/domain-model/src/checks/stall.rs::open_stall_on`).
- **Cases and the limit** (`Task.stalls`, table `task_stalls`): each stop after the wakes opens a case the
  orchestrator settles only with an instruction; `close` is refused with `stall_never_closes` (decision
  `a-stopped-node-is-never-closed`) and a case Alondra leaves unsettled tells the node to go on, or leaves a delivery
  with the user. Once `stalls` reaches `STALL_ATTEMPTS` and no delivery waits (`stops_for_the_user`), the next stop is
  recorded with its card owned by the user, not the orchestrator, and that card (`SystemCard::TurnEnded`, id
  `stalled-…`, `is_stopped_card`) offers `go-on`, `review-as-is` (a PR not delivered reaches the user unvalidated,
  `OpenPrPending::Deliver{unvalidated}` and `TaskValidation.waived`) and `cancel`. The node rests on it, so its host
  is releasable; nothing is cancelled, closed or delivered until the user answers, and the answer resets `stalls`.
- **Contradictions in a row** (`recoveries: u8`, `ending: bool`, `replacing: bool`,
  `domain/src/lifecycle/contradiction.rs`): a second count, apart from the empty turns. A contradiction is a fact the
  lifecycle checks against its own state (`contradiction`, `contradicts`): `TurnEndUnapplied`, a turn end the lifecycle
  could not apply while its turn is open, or `HostLost`, an execution that runs work with no host to take over. Its
  recovery comes from the count (`recovery`): the first takes its own (`CloseTurn` for a turn end: the open turn ends
  as `EmptyTurn::Contradicted` and the node is woken with what happened), the next ones up to `RECOVERIES = 2` replace
  the host (`replaces_host`, acted on by the SDK owner, `engine-sdk/src/sdk_owner.rs`, which stops the host so one
  that resumes the same session takes its place; the host's end clears `replacing`), and the one after opens the
  orchestrator's case, never a user card while `stops_for_the_user` does not hold. `keeps_recoveries` says which events
  leave the count as it is; a turn the provider ended, a question, work of the node's own, an input, a card or a
  delivery resets it. What the provider reported and Alondra could not apply (a turn end the domain refused, an
  observation discarded whole, a result the normalizer could not read, a lost transport) is recorded as
  `EvidenceUnapplied` through `RecordUnappliedEvidence`, which only Alondra sends; it changes nothing else.
  A host's own state (`HostState`, `contradiction_of`, recorded with `RecordHostState`) is checked the same way:
  `TurnClosedByHost` (`CloseTurn`), `InputVanished` (`HandAgain`: the pending input goes again with its text),
  `NeverOpened`, `StreamEndedMidTurn` and `NativeGone` (`ReplaceHost`); `StorageUncertain` evidence of an adopted
  host is `HostUnreliable` (`ReplaceHost`). The second and third in a row escalate as above.
  Four signals that a clock or a sweep used to wait out are contradictions of the same count, each recorded by a
  command only Alondra sends: `RecordOwnerEnded` (the thread that owns a working node's host panicked or stopped:
  `OwnerEnded`, `TakeOver`, a new owner adopts or replaces the host; at rest it records nothing. The owner counts
  as ended before it records this, so the takeover it asks for from its own thread never takes it for a live owner.
  A permit issued for the node while the new owner is set up goes to that owner),
  `RecordForceUnapplied` (the stop control's receipt refused a forced stop the user asked for: `ForceUnapplied`,
  `ReplaceHost`, and the owner kills the host's processes; with no forced stop asked it records nothing),
  `RecordProviderIdle` (the provider is idle while the node's finished work waits for a turn to take up its
  notice: `WakeUntaken`, `Wake`, the node is told `WORK_ENDED` once) and, through `RecordHostState`, a decision the
  user answered that the host no longer lists by its epoch (`DecisionGone`, `AbortDecision`: the decision ends as
  aborted and the turn goes on). A decision the user has not answered is never gone.
- **Disk** (`DomainState.disk_short`, table `disk_room`): the machine watch records whether the disk has room for one
  more build (`RecordDiskRoom`, `crates/engine-admission/src/machine_watch.rs::record_build_room`) when that changes.
  It explains no turn that ends empty: the node is woken and counted as with room, and the wake adds
  `SHORT_DISK_WAKE`, which asks it to call `wait_for_machine` if the disk is what stopped it. That call pauses the
  node (`PauseReason::Declared`), the gate shows it as held by the disk (`TurnHold::Disk`) and resumes the same
  execution once there is room. `TurnAwait::Machine` is no longer written: a journal of an older version that ends on
  it is a wait that lapsed, and `end_lapsed_awaits` wakes its node.

### M-LIFE-5 · Obligation (`obligation()`)

```toml state-machine
id = "M-LIFE-5"
code = ["crates/domain/src/lifecycle/obligation.rs::obligation"]
truth = ["derived", "sqlite:api_failures"]
```

- **Kind**: derived. **Defined in**: `crates/domain/src/lifecycle/obligation.rs::obligation`, `Party × Owed`, `since = owed_since` (revision at which it changed).
- **Total**: for every non-terminal state it returns `Some`: `Waiting` carries non-empty `Decisions` and `waits_on` covers the three `Owner`s; `Delivered` falls to `gate`; `Executing` falls to `by_activity` (which covers every `Activity`). `Completed/Cancelled` → `None`. Checked, no gaps.
- **Adjustments outside the aggregate**: `DomainState::obligation_with` (`crates/domain-model/src/ownership.rs::obligation_with`) changes the obligation to `Answer` (returned delivery waiting for the orchestrator) or `Replan` (cancelled dependency / rejected plan): the aggregate never produces `Owed::Replan`.
- **Deadlines**: `obligation_policy.rs` (`HAND_INPUT` 5 min), applied by `obligation_watch` (out of scope: ENGINE). `ANSWER` left with #516 and `WAKE` with the stalled-node recovery work (phase 3).
- **Since #516** (at `68770a298`): `ANSWER` is gone; only `HandInput` and `Wake` had a deadline. Since the stalled-node recovery work (phase 3) only `HandInput` has one: a node owed a wake is woken by the event that makes it due (the provider going idle, a turn that ends), never by a clock. `Owed::Answer` and `Owed::Replan` stay as obligations (the task still reads as waiting for the orchestrator) but no clock acts on them: what the orchestrator owes is settled by the end of its handled turns (M-ORCH-5).

### M-LIFE-6 · Task row `tasks.state` and flags

```toml state-machine
id = "M-LIFE-6"
code = ["crates/domain-model/src/model.rs::TaskState", "crates/domain-model/src/checks.rs::derive_states", "crates/core/src/tasks.rs::TaskState"]
truth = ["sqlite:tasks", "sqlite:task_cancel_reason", "sqlite:task_history", "sqlite:task_projects"]
states = "crates/domain-model/src/model.rs::TaskState"
variants = ["NotStarted", "Running", "NeedsYou", "AwaitingBlocker", "ForYourReview", "WaitingDependency", "Closing", "Done", "Cancelled"]
terminals = ["Done", "Cancelled"]
```

- **Kind**: implicit, derived with validation. **Defined in**: `crates/domain-model/src/model.rs::TaskState` (`TaskState` with 9 values), `Task` (`started`, `agent_id`, `final_presentation`, `ending`, `wrap_up`, `pending_user_inputs`, `dependencies`, …).
- **How it is written**: (1) `materialize` after every lifecycle decision sets `agent_id`, `started`, `ending` and the phase's `TaskState` (`crates/domain-model/src/lifecycle.rs::same_lifecycle_as`); (2) `derive_states` / `state_within_phase` picks the attention state within the phase (`crates/domain-model/src/checks.rs::derive_states`, `crates/domain-model/src/lifecycle.rs::state_within_phase`); (3) `derive_loaded_states` keeps `WaitingDependency` on open (`crates/domain-model/src/checks.rs::derive_loaded_states`).
- **Validation**: `agrees` (`crates/domain-model/src/lifecycle.rs::agrees`) for every task "touched" in the commit (`crates/domain-rules/src/rules.rs::apply`) and on load: node/start/ending equal to the execution; phase ↔ state compatible; required cards actionable.
- **Copies that can diverge**: `dependencies` (row) against `Progress::Dependency` (aggregate, dead) and `Await::Tasks` (aggregate, only after a turn): the dependency wait of a task no execution runs is `AwaitingTasks` in the aggregate, recorded from the row's relations by `record_start_waits` at the end of every command (F-LIFE-1, fixed). `wrap_up.post_merge_work` (row) against `post_merge` (aggregate): synchronized in `declare_post_merge`/`end_post_merge`/`adopt_declared_post_merge` (`crates/domain-model/src/lifecycle.rs::adopt_declared_post_merge`).
- **Terminals**: `Done`/`Cancelled` only from the phase; `derive_states` does not touch terminal rows.
- **Why a task in progress runs**: `running_reason` (`crates/domain-model/src/running_reason.rs::RunningReason`, a closed list: `working`, `commands`, `disk`, `memory`, `turn`, `usage`, `provider_api`, `github`, `tasks`, `alondra_step`, `paused`) is recorded after every derivation (`crates/domain-model/src/running_reason.rs::record_running_reasons`). A `Running` row always has one (the triggers `running_task_reason_insert` and `running_task_reason_update`, created in `crates/store-sqlite/src/repository.rs::add_running_reason_columns`, abort an insert or update that leaves a running task without it; the CHECKs on the columns only restrict the allowed values; `github` is newer than its CHECK, so the row keeps it as `provider_api` and the reading of the store derives it again from `task_github_waits`), and so does a started task in progress that rests waiting for other tasks. `turn_held` (`crates/domain-model/src/running_reason.rs::TurnHold`: `slot`, `memory`, `disk`) is what the gate last recorded (`RecordTurnHolds`) for a turn it has not given.

### M-LIFE-7 · `Situation` and `Tally`

```toml state-machine
id = "M-LIFE-7"
code = ["crates/domain-model/src/situation.rs::Situation", "crates/domain-model/src/situation.rs::Tally"]
truth = ["derived"]
states = "crates/domain-model/src/situation.rs::Situation"
variants = ["Working", "Waiting", "NeedsYou", "Paused", "Delivered", "Finished", "Cancelled"]
terminals = ["Finished", "Cancelled"]
```

- **Kind**: derived. **Defined in**: `crates/domain-model/src/situation.rs::situation`; computed by `ReadIndex::build` per task (`crates/domain-model/src/read_index.rs::build`) with `StartProblems::situation` → `situation_with`.
- **Reads**: `task.state` (terminals), the inbox listing, `task_activity` (closed node), `node_closing`, `obligation_of` (M-LIFE-5), cards and `awaits` of the aggregate, `answered_wait`, `task_handed_back`, `finishing_intent`. `Tally` decides block and counters (`crates/domain-model/src/situation.rs::Tally`, `crates/domain-model/src/read_index.rs::of_tasks`, `crates/views/src/lib.rs::activity_counts`, `crates/views/src/task_lists.rs::active_items`; `active_items` at `3fc0370ea`). Which tasks enter those blocks at all is M-CARDS-13 (since #536 every task that has not ended does).
- **Real precedence**: terminal row → inbox `needs_you` → closed node (`Waiting(Slot)`) → delivered and node closing → turn/work → user pause or `Await::Instruction` → user cards → delivered phase → cancellation in progress → wait for an obligation.
- **An accepted delivery** reads `Delivered(Closing)` from the user's acceptance on, merge included, never `Delivered(ForReview)`: what is left is Alondra's (`crates/domain-model/src/situation.rs::delivery_accepted`).
  A pull request its node opens while it cleans up, with nothing merged, was never reviewed: the delivery is withdrawn (`HandedBack`), the task is in progress again and its node is told to present it (`crates/domain-rules/src/rules/transition.rs::go_on_with_prs_opened_after_acceptance`).
- **Whose slot**: a task whose situation is `Waiting` for a step of Alondra's, or `Delivered` and accepted, counts as `Working` while it owns a slot (`TaskReading::uses_slot`, from `crates/domain-model/src/slot.rs::takes_slot`).

### M-LIFE-8 · `LiveState` / `TaskActivity` / node state in `/runtime`

```toml state-machine
id = "M-LIFE-8"
code = ["crates/domain/src/lifecycle.rs::LiveState", "crates/domain-model/src/node_machine.rs::TaskActivity", "crates/domain-model/src/lifecycle.rs::live_state", "crates/core/src/model.rs::NodeState", "crates/core/src/model.rs::NodeStatus"]
truth = ["derived"]
states = "crates/domain/src/lifecycle.rs::LiveState"
variants = ["Paused", "Working", "WaitingUser", "WaitingCapacity", "WaitingTask", "RunningCommands"]
```

- **Kind**: derived. **Defined in**: the aggregate's `LiveState` (`crates/domain/src/lifecycle.rs::LiveState`), adjusted by `DomainState::live_state` (`crates/domain-model/src/lifecycle.rs::live_state`) and wrapped in `TaskActivity` (`crates/domain-model/src/node_machine.rs::TaskActivity`).
- **A delivery the user sent back**: the aggregate keeps that delivery under review until the node presents again (`HandedBack` is written only when the delivery is withdrawn or replaced), so `live_state` and `obligation_of` read what the user sent back from the delivery's feedback (`task_handed_back`) and report the node's work on it as `Working`: a turn, an input on its way, or work of its own that outlived its turn (`working_on_reply`, `OwnWork`; `crates/domain-model/src/lifecycle.rs::live_state`, `crates/domain-model/src/ownership.rs::obligation_with`). A task whose node works on changes the user asked for is never `WaitingUser(delivery)` nor owed by the user, whatever its turn does; when the node presents again the new delivery waits for the user as before.
- **Commands Alondra runs for the node**: a turn that ends while commands the node handed over with `run_command` still run awaits them (`Await::Commands`, `crates/domain-model/src/lifecycle.rs::turn_await`), so the task is `RunningCommands`, owed by Alondra (`Owed::Commands`) and shown as waiting, never as an empty turn; the end of the last one tells the node once (M-CARDS-11).
- **GitHub's rate limit held back its delivery**: a turn that ends while the task has a `github_wait` awaits GitHub (`Await::Github`, `crates/domain-model/src/lifecycle.rs::turn_await`), so the task is `WaitingCapacity(Github)`, owed by Alondra (`Owed::Room(Capacity::Github)`) and shown as waiting, never as an empty turn, and it lends its working slot (M-LIFE-22); the wait ends as M-CARDS-11 says.
- **The reason shown for a task in progress** (`crates/domain-model/src/running_reason.rs::running_reason`): a pause of the user or in the queue gives `paused`; work in a turn or of its own with its host open gives `working`; a turn the gate holds gives `disk`, `memory` or `turn`, never `working` with the host released; `RunningCommands` gives `commands`, a usage limit `usage`, an API failure `provider_api`, a delivery GitHub's limit held back `github`, `WaitingTask` `tasks`, and a step Alondra owes `alondra_step`.
- **Copies and derivatives**: `ReadIndex` keeps `situation`, `activity` and `live` per task side by side (`crates/domain-model/src/read_index.rs::build`). `crates/engine-ports/src/live_view.rs::from_lifecycle` translates `sdk_live` into the inherited model's `NodeState`/`NodeStatus` for the node list: every `Working(Alondra(_))` (starting, delivering, waking, waiting for the orchestrator, merging, finishing) comes out as `Working`/`Busy`, while `Situation` treats it as waiting (see H-LIFE-3).

### M-LIFE-9 · Node phase (`NodePhase`) and node pause

```toml state-machine
id = "M-LIFE-9"
code = ["crates/domain-model/src/node_machine.rs::NodePhase", "crates/domain-model/src/node_machine.rs::Pause", "crates/domain-model/src/node_machine.rs::node_next"]
truth = ["sqlite:agents", "sqlite:task_released_nodes"]
states = "crates/domain-model/src/node_machine.rs::NodePhase"
variants = ["ThroughSdk", "Closed"]
terminals = ["Closed"]
initial = ["ThroughSdk"]
transitions = ["ThroughSdk -> Closed"]
```

- **Kind**: explicit. **Defined in**: `crates/domain-model/src/node_machine.rs::NodePhase`, `node_next` (`node_next`).
- **States**: `NodePhase ∈ {ThroughSdk, Closed}` (any old value reads as `Closed`). `Pause{reason, since, cut, turn_since, cleanup ∈ {Pending, Terminated, Done}, released}` (`Terminated` is only read back from an older daemon's state).
- **Events**: `SessionClosed`, `Paused`, `PauseCleanup`, `PauseReleased`, `Resumed`. The node's pause is mirrored as a `Pause` card in the aggregate (`hold_node_pause`, `hold_node_pause`); its end decides `PauseEnded` or, if the aggregate refuses, the task would be left stranded or its node would rest still owing its delivery a step, as work left for after the merge (`rests_owing`, `crates/domain-model/src/lifecycle.rs::rests_owing`), `Resumed` with text (`end_of_pause`, `end_of_pause`). A disk pause of a task that rests with nothing pending and no wait but the machine's always ends as `Resumed` with the line that the disk has room again (`DISK_ROOM_AGAIN`), since nothing else would wake its host: `PauseEnded` alone would leave it resting.
- **Terminals**: `Closed` is terminal for the node; `node_next` rejects everything except a repeated `SessionClosed`.

### M-LIFE-10 · Node closing / wrap-up

```toml state-machine
id = "M-LIFE-10"
code = ["crates/domain-model/src/model.rs::WrapUp", "crates/domain-model/src/model.rs::NodeEnd", "crates/domain-model/src/checks.rs::node_closing"]
truth = ["sqlite:task_wrap_ups", "sqlite:task_cleanup_turns", "sqlite:task_merged_ends", "sqlite:task_undone_points", "sqlite:node_last_words", "sqlite:task_stalls"]
```

- **Kind**: implicit. **Defined in**: `Task.wrap_up` (`asked_at`, `cleaned_at`, `node: Option<NodeEnd>`, `post_merge_work`, `left_undone`, `close_cancelled`, `cleanup_turn: Option<CleanupTurn>`) + `node_closing()` (`crates/domain-model/src/checks.rs::node_closing`: terminal, `wrap_up.node` or confirmed cleanup) + `in_cleanup`, `wraps_up`.
- Governs rule 8 of the doc (nothing asks, nobody resumes it). `RecordNodeEnd` drains everything at once if the task ends (`crates/domain-rules/src/rules.rs::apply`), or releases the execution if not.
- **End by merged work** (`work_merged`, table `task_merged_ends`; `rules/merged_work.rs`): a task not in a turn whose last
  open PR is merged or closed, one at least merged, records the lifecycle's `WorkMerged` and ends `Completing`. Only
  `ObservePrState` and `ReviewWaits` (the daemon's start) ask, so no time decides it. It does not end with declared work
  after the merge or a user message unanswered; with unproven checklist points the system card `MergedUnproven` asks
  once, answered «close» (ends) or «resume» (ends the pause, tells the node). After every command the unanswered card is
  withdrawn once what it says stops being true (a turn runs, another PR is open, a user message waits, the task ends), and
  asked again under a new id once the task is parked like that again (`keep_merged_question_current`). A node of such a task
  is closed like a cancelled one's (`Due::Cancelled`): never asked to clean up. A second observation finds the task
  ending and does nothing; `Reopen` resets the field with the wrap-up. `RecordNodeEnd` with `KeptByUser`/`UsersOwn`
  no longer marks worktrees: the closer releases them first, and `Cleanup` is not drained while a record is open.
- **Points left undone** (`left_undone`, table `task_undone_points`; `rules/merged_work.rs`): a node of an accepted and
  merged task names in `cleanup_done` (`not_done`) every point of the approved plan it will not do. That confirms nothing:
  it raises a blocking `MergedUnproven` card with the points and reasons, so the task reads `NeedsYou`. While
  it is open the end of a turn owes nothing (`owed_step`, `rest_after_cleanup_request`): the node is not woken. «close_undone»
  records the points in `left_undone`, which `checklist_owed` no longer counts, and confirms the cleanup; «go_on» tells
  the node. Closing a paused task from its card records its points too. When the orchestrator gives one of the points to
  another task (`take_plan_items`), the node is told, since its turn is over. The card is withdrawn once the points owed are no
  longer those, the delivery stops being settled or a final result is presented. `Reopen` resets the field with the
  wrap-up, and so does a delivery that stops being settled.
- **Cleanup turn** (`CleanupTurn ∈ {Began, Rested}`, table `task_cleanup_turns`): what the node did with the request
  to clean up when it never called `cleanup_done`. `wrap_up_step` clears it when it asks and when the delivery stops
  being settled; a turn that begins while the request is open sets `Began` (`crates/domain-model/src/lifecycle.rs::turn_began`), and the end
  of that turn, by itself or with its host (`crates/domain-model/src/lifecycle.rs::record_host_ended`), with the execution
  resting, no pending input and no card sets `Rested`
  (`crates/domain-model/src/lifecycle.rs::rest_after_cleanup_request`). `Rested` is the fact on which the closer ends an SDK node that never
  confirmed (M-ENGINE-10); a new turn sets `Began` again. So is a pause of Alondra's own (the gate's or the usage
  limit's) holding the request from the node (`crates/domain-model/src/node_machine.rs::cleanup_held_by_alondra`): nothing reaches it before
  that pause ends. It replaced the cleanup wait (`close_free_nodes_after`,
  30 min by default) for SDK nodes: no time decides it.
- **Re-checked after #505** (at `3fc0370ea`): the domain side is unchanged (`node_closing` `crates/domain-model/src/checks.rs::node_closing`,
  `RecordNodeEnd` `apply`). What changed is when the engine asks for it: the SDK owner's stop now waits for
  the input or control it is handing to the host to get its receipt before the host is told to end (M-ENGINE-10).
  A close therefore no longer leaves, by itself, the uncertain receipt that made the store refuse the end of an
  ended task (`UnresolvedDispatch`, `crates/store/src/lib.rs::commit` with `dispatch_holds_execution` `dispatch_holds_execution`). An
  uncertain receipt can still come from a host that dies on its own mid-handoff, from a handoff that times out
  (`io_timeout`), or from a second live owner of the same node (F-ENGINE-12, branch 2); then the closer's retry
  and its card after `MAX_FAILURES` apply as before.

### M-LIFE-11 · Held plan review

```toml state-machine
id = "M-LIFE-11"
code = ["crates/domain/src/lifecycle.rs::plan_revision", "crates/domain/src/lifecycle.rs::TaskLifecycle"]
truth = ["derived"]
```

- **Kind**: implicit, in the aggregate. **Defined in**: `plan_reviews: BTreeMap<InteractionId, u64>` + `plan_revision` (`crates/domain/src/lifecycle.rs::plan_revision`).
- `HoldForPlanReview` only before admission; `Admit` is refused while any is held (`crates/domain/src/lifecycle/commands.rs::transition`). Outside `state`: survives `Finish` and `Reopen`.

### M-LIFE-12 · Doubtful deliveries

```toml state-machine
id = "M-LIFE-12"
code = ["crates/domain/src/lifecycle.rs::TaskLifecycle", "crates/domain/src/lifecycle.rs::Decisions"]
truth = ["derived"]
```

- **Kind**: implicit, in the aggregate. **Defined in**: `doubts: card → input`, `settled: set<input>` (`crates/domain/src/lifecycle.rs::TaskLifecycle`).
- Events `DoubtHandoff`, `SettleHandoff`, `ResendUntaken`, `ResendDoubtful`; `Finish{Cancel}` moves the doubts to `settled`.

### M-LIFE-13 · Inherited reducer of `crates/core`

```toml state-machine
id = "M-LIFE-13"
code = ["crates/core/src/tasks.rs::TaskState"]
truth = ["memory"]
states = "crates/core/src/tasks.rs::TaskState"
variants = ["NotStarted", "WaitingDependency", "Running", "NeedsYou", "InReview", "Closing", "Done", "Cancelled"]
terminals = ["Done", "Cancelled"]
```

- **Kind**: explicit, in memory. **Defined in**: `core::tasks::TaskState` (8 values, `crates/core/src/tasks.rs::TaskState`) with the matrix `Board::apply_fact` (`crates/core/src/tasks.rs::apply_fact`) and `core::states` (table `NODE_TABLE` of node states by hook evidence).
- **Source of truth**: lives only in memory in `Live.view` (`crates/daemon-engine/src/live.rs::Live`) for nodes seen through hooks (`claude --bg`); SDK nodes are overwritten from the lifecycle (`from_lifecycle`). A parallel source of truth only for non-SDK nodes; `client-port/src/i18n.rs` still imports its enums.
- **Persistence and restart**: not persisted; rebuilt from hooks after startup.

### M-LIFE-14 · `crates/machine-model` (model test; not a machine)

```toml state-machine
id = "M-LIFE-14"
code = ["crates/machine-model/src/lib.rs"]
truth = ["memory"]
```

- Runs the gate's own turn permits (`Permits`, M-ENGINE-33) and holds of an execution; `turn_permit_tests` checks that no
  history leaves a turn let go on with nobody carrying it.
- Models, with the real domain: deliveries, questions to the user and to the orchestrator, permissions, background work, PR, empty turns, host death and stop, late and repeated facts (deduplicated by the model's own cursor, `crates/agent-application/src/lib.rs::facts`), restarts, slots, memory, disk, usage, account move, priority, cleanup.
- **Does not model** (0 occurrences in `lib.rs`): interrupt and `ForceStop`, `ReopenTask`, `HostReleased/Retaken`, `InputDropped`, `InputHeld`, `Unprompted` turns, compaction (since #507 only the replay of an older `Compacted` record can produce it, see M-LIFE-1), held plan review (`SettlePlanReview`), Codex, `RecordClaudeHold`, `DecisionAborted`, work after the merge (`DeclarePostMergeWork`), merge authorization. Nor tasks created with unstarted dependencies except `history_with_a_dependency`, which checks neither block nor counter (see F-LIFE-1). Only `world::history_with_commands_and_waits`, `world::history_with_slot_changes` and `world::history_with_checks_and_roles` drive `RunCommands` and `WaitForTasks`; only the last finishes the checks of pull requests, writes approved specs and changes the agent of a task in stages, and its property is that no task stands still with nobody on it. `KNOWN_GAPS` is empty (`crates/machine-model/src/tests.rs::KNOWN_GAPS`), and the doc says "no known gaps" while admitting that it reimplements the gate and the host owner.
- **Since #516** (at `68770a298`): the model's orchestrator ends a handled turn every ten minutes of its clock unless the usage limit holds it, and reads every reminder (`orchestrator_inbox::owed(&state, &|_| true)`, `machine-model/src/lib.rs` `turn_ended`). It never models an orchestrator that cannot end a turn handled (failing launches, an ambiguous batch), so the gap of F-ORCH-3 is outside what it checks.
- **At G12** (`b479c4f7c`): the model now drives merge authorization (`merge_authorized`: claim, confirm, observe
  merged) and calls the pure decisions of the gate, the owners and the move (`admission::turns_to_grant`,
  `admission::ordered`, `provider_transition::ready_in`), still around its own slots and
  hosts. Every other step above is still not driven. They are listed as what the model does not cover in the
  module doc of `machine-model/src/lib.rs` and in `task-states.md` ([Rules](task-states.md#rules)), which no longer
  says «no known gaps»: `KNOWN_GAPS` keeps its meaning, rules the code does not apply yet, and stays empty.

### Findings

#### F-LIFE-1 · An unstarted task that waits for other tasks shows as "Queued" (slot wait), not "Waiting for tasks"
**Status: FIXED** in #553, in the lifecycle aggregate as its single source (the user decided on 2026-11-23
that the wait is a state of the task's machine, not something read beside it). A task no execution runs and whose
dependencies have not landed is `AwaitingTasks{tasks, start}`: it owes `(Party::Tasks, Owed::Tasks)` (or the plan
review's `Answer`) and `Admit` refuses it with `AwaitsTasks`, so no node takes it. `record_start_waits`
(`domain-model/src/lifecycle.rs`), at the end of every command, records `WaitsForTasks{tasks}` when the set of tasks it
may not start before (`unmet_dependency_ids`) differs from the one its lifecycle waits for, and `TasksLanded` when that
set is empty: the task enters the wait in the command that creates it, follows `SetDependencies`/`SetRelations`, leaves
it in the command that lands its last dependency, enters it again when a dependency is reopened, and ends it with
`Finish` when cancelled. A reopened task waits the same way from `Queued` and starts again at its stage.
`AssignTask` on a waiting task, and the orchestrator's `launch` of one, are refused with `dependency_not_done`. Tasks stored waiting before this record existed
load as they were kept; `ReviewWaits`, the first command the daemon sends on start, records their wait. The read beside
the lifecycle in `obligation_with` is gone. Tests:
`lifecycle_tests::an_unstarted_task_records_its_wait_for_another_until_it_lands`,
`situation_tests::an_unstarted_task_that_waits_for_another_waits_for_tasks_not_for_a_slot` (without the fix:
`Waiting(Slot)`), `store-sqlite` `a_stored_wait_from_before_the_lifecycle_recorded_it_is_recorded_on_the_first_command`,
and in `crates/domain/tests/lifecycle.rs` the three tests of `AwaitingTasks` plus the property tests that now
generate `DependenciesLanded`.
**Class**: CONFIRMED · **Severity**: S2 (wrong visible state and counters; nothing is lost) · **Probability**: high (every task created with `dependencies`, e.g. stacked phases, goes through this while its dependency has not landed) · **Overlap**: no task in the plans of related work and no open issue covers it (#323 is about the outcome of dependents when one is cancelled, not their visible state). `git log` of `situation.rs`: no related changes since #297. The evidence is new.
**Status**: still holds at `3fc0370ea`. #536 only changes which tasks the Tasks list shows (every task that has not ended is in the active list, M-CARDS-13); the block each one goes to still comes from `Tally` of its `Situation`, which #536 does not touch. Refreshed refs at `3fc0370ea`: `LifecycleRecord` `crates/domain-model/src/lifecycle.rs::LifecycleRecord`, `event()` `event`, `plan_lifecycle` `plan_lifecycle`, `state_within_phase` `state_within_phase`, `waits_are_over` `crates/domain-model/src/checks.rs::waits_are_over`, blocks `crates/views/src/task_lists.rs::active_items`.
- **Invalid state/transition and broken invariant**: rule 1 of `task-states.md` ("`Situation` … nothing else decides a label, a block, a count") and the definition of `Tally::Waiting` ("It waits for something else: other tasks", `crates/domain-model/src/situation.rs::Tally`). There are two sources of truth for "waits for tasks": the row (`TaskState::WaitingDependency`, `dependencies`) and the aggregate. The aggregate does not know it before the first turn, so `Situation` says something different from the row.
- **Evidence**:
  1. `LifecycleRecord` has no variant for `WaitForDependencies`/`DependenciesResolved` (`crates/domain-model/src/lifecycle.rs::LifecycleRecord`); `event()` cannot produce them (`event`). `Progress::Dependency` (`crates/domain/src/lifecycle.rs::Progress`) is unreachable in production.
  2. Creating the task only records `Planned` (`plan_lifecycle`, `crates/domain-model/src/lifecycle.rs::kept_lifecycles_agree_with_journals`) → `Unstarted`.
  3. The row does become `WaitingDependency`: `state_within_phase` → `waits_are_over(t).is_err()` (`crates/domain-model/src/lifecycle.rs::state_within_phase`, `crates/domain-model/src/checks.rs::waits_are_over`).
  4. `owes()` for `Unstarted` without plan reviews → `Room(Gate)` (`crates/domain/src/lifecycle/obligation.rs::owes`); `obligation_with` changes it to `Replan` only if the dependency is cancelled or the plan was rejected (`crates/domain-model/src/ownership.rs::obligation_with`).
  5. `situation_with`: no cards, no node, not delivered → `Waiting(match Room(Gate) => WaitsFor::Slot)` (`crates/domain-model/src/situation.rs::situation_with`).
  6. `Tally`: `Waiting(Slot)` → `Tally::Queued` (`crates/domain-model/src/read_index.rs::tally`); block "Queued / En cola" (in queue) and the `queued` counter in the header and the Live Activity (`crates/views/src/task_lists.rs::active_items`, `crates/domain-model/src/read_index.rs::of_tasks`, `crates/views/src/lib.rs::activity_counts`).
  7. The detail does say "Waits for “X”" because `slot_fact` falls into `chained` (`crates/views/src/task_state.rs::chained`, `chained`): the row sits in the queue block with text about waiting for another task.
- **Minimal sequence**: 1) `CreateTask{a}`; 2) `CreateTask{b, dependencies:[a]}`; 3) build `ReadIndex`: `b.situation == Waiting(Slot)`, `tally == Queued`, while `tasks[b].state == WaitingDependency`.
- **Impact**: the "Queued" block and the "queued" number in the header/Live Activity include tasks that wait for another task, not for a slot; the "Waiting" block omits them. With several stacked phases the user sees a long queue that does not move when slots free up.
- **Deterministic test and ablation**: a domain test in `crates/domain-model/src/situation_tests.rs` (or `views/src/tests.rs` for block and counters) with two tasks created by commands, no clock: assert `Situation::Waiting(WaitsFor::Tasks)` and `Tally::Waiting` for `b`. Today it fails with `Waiting(Slot)`. Ablation: remove the fix and see the same failure.
- **Expected fix and files**: the task-wait of an unstarted task must be known by the source `Situation` reads: either the aggregate (record `WaitForDependencies`/`DependenciesResolved` from `derive_states`/`ReviewWaits`, which also stops `Progress::Dependency` being dead code), or `obligation_with` returns `Owed::Tasks` when the row is `WaitingDependency` and unstarted. Files: `domain-model/src/{ownership.rs,lifecycle.rs,rules.rs}`, new test.

#### F-LIFE-2 · Reopening a task whose SDK node the user left open creates a `claude --bg` execution nobody runs
**Class**: CONFIRMED in the domain (the part of the engine that leaves the task idle is H-LIFE-4) · **Severity**: S2 (the task stays "Delivering message" with no host accepting its facts; cancelling it is the way out) · **Probability**: low (needs "Leave it open" on the closing card and then `ReopenTask`) · **Overlap**: none in the plans of related work or in issues. `git log -S` of that line: no changes since #297. The evidence is new.
**Status**: still holds at `3fc0370ea`. #536's `reopen_requests_with_open_tasks` does not reach it: `ReopenTask` still requires the request to be open (`reopen_guard`, `crates/domain-model/src/guards.rs::reopen_guard`), so the request is never closed at that point. Refreshed refs at `3fc0370ea`: `ReopenTask` `crates/domain-rules/src/rules.rs::apply` (kept node and synthetic execution `apply`), host stamp `claude-bg` `crates/domain-model/src/lifecycle.rs::control_of`, `current_sdk` `current_sdk`.
- **Invalid state/transition and broken invariant**: every node runs through the Agent SDK host: the domain still admits new `claude --bg` executions, and does so on a node that runs through the SDK, so the task's current execution and the node's real host diverge.
- **Evidence**:
  1. The closer records `NodeEnd::KeptByUser` when the user chooses to leave the node (`crates/engine-sdk/src/task_closer.rs::close_one`); neither that path nor `crates/daemon-engine/src/cleanup.rs::closed_task_worktrees` closes the session, so `agents[a].phase` stays `ThroughSdk` (alive).
  2. `ReopenTask` (`crates/domain-rules/src/rules.rs::apply`): `released` is false (node alive and no other task), `node_gone` only looks at `Closed|Gone`, so `kept = Some(a)` and `Admitted{node: a, execution: None}` + `ResourceAvailable` is decided.
  3. `execution: None` becomes a host stamp `claude-bg` (`crates/domain-model/src/lifecycle.rs::event`).
  4. From then on every SDK host fact of `a` is refused: `current_sdk` requires the current generation and a host other than `claude-bg` (`crates/domain-model/src/lifecycle.rs::current_sdk`), used by `record_runtime_facts`, `record_turn_boundary`, `record_host_ended`, … (`every_task_journaled`, `record_turn_boundary`, `record_host_ended`, `record_runtime_facts`).
  5. `admitted_through_sdk` becomes false (`crates/domain-model/src/read_index.rs::admitted_through_sdk`), so the task does not pass through the gate (`crates/domain-model/src/node_machine.rs::passes_gate_in`); `task_activity` still reads it as `Live` because the node phase is `ThroughSdk` (`crates/domain-model/src/node_machine.rs::task_activity`) → `Working(Alondra(Delivering))` → `Situation::Waiting(Step(Delivering))`.
  6. `ReopenTask` emits no `NotifyAgent`: nobody tells the node the task is back.
- **Minimal sequence**: 1) an SDK task (`AdmitExecution`) delivers and is accepted; 2) closing: the user answers "Leave" → `RecordNodeEnd{KeptByUser}` → `Done`; 3) `ReopenTask` → `claude-bg` execution of generation g+1 in `InputPending`; 4) any `RecordRuntimeFacts{generation: g}` → `stale_execution`; with g+1 → `invalid_input`.
- **Impact**: the row says "Delivering" forever; the node's facts are discarded; the `HandInput` deadline does not act (no recorded exit and no own host, `crates/daemon-engine/src/obligation_watch.rs::observe`, `apply`).
- **Deterministic test and ablation**: a domain test in `crates/domain-model/src/tests.rs`, an SDK variant of `a_task_reopened_with_its_node_kept_by_the_user_keeps_working_with_it` (`crates/machine-model/src/tests.rs`, which today only covers `claude --bg`): admit through `AdmitExecution`, close with `KeptByUser`, reopen, and check that the current execution is not `claude-bg` (or that the task is left without a node, depending on the product decision) and that a `RecordRuntimeFacts` from the node is accepted. Today it fails on the host assert.
- **Expected fix and files**: never admit `execution: None` for an SDK node. Either the reopened task is left without a node (as with `Closed|Gone`) and the gate starts a new SDK execution that resumes the session, or `AdmitExecution` is recorded with the SDK identity of the kept node. Files: `rules/close_rules.rs` (`ReopenTask`), test.
- **Status: fixed** in #552 (commit `56d796f26`) with the default decision: `ReopenTask` no longer keeps the node (every live node runs through the SDK, `NodePhase` has only `ThroughSdk` and `Closed`), so a reopened task waits with no node in the launch queue and the gate's start resumes the saved session. Tests: `sdk_node_tests::a_task_reopened_with_its_sdk_node_kept_by_the_user_waits_for_a_new_execution_that_is_heard` (replaces `reopening_with_the_original_node_kept_cannot_change_its_native_session_account`, which asserted the old behaviour) and `tests::a_task_reopened_with_its_node_kept_by_the_user_waits_for_a_new_node` (replaces `…_keeps_working_with_it`). Ablation: restoring the kept node makes both fail on the node assert.

### Hypotheses

#### H-LIFE-1 · A repeated `TurnStarted` after its `TurnEnded` reopens the turn and its end is swallowed: "Working" with no turn
What is claimed: the domain journal stores neither provider cursor nor stamp (`event()` always uses "current cursor + 1" and the current stamp, `crates/domain-model/src/lifecycle.rs::control_of`), so the aggregate cannot refuse a repeated fact. A `TurnStarted{X}` with the activity in `Resting/Awaiting` opens a new turn (`crates/domain/src/lifecycle/observations.rs::provider_turn_started`, `provider_turn_started`). The next `TurnEnded{X}` is ignored because `turn_end_recorded` already sees an end of X since the last `Admitted` (`crates/domain-model/src/lifecycle.rs::turn_end_recorded`, `awaited_before_start`). Result: `Activity::Turn` with no end → `Owed::Turn`, `Situation::Working(Turn)`, no deadline, until the host dies.
Missing to confirm: that a restart can re-deliver already-applied facts to the domain, that is, whether the `RecordRuntimeFacts` commit and the advance of the normalization checkpoint (`provider_normalization_checkpoints`) are atomic (STORE/ENGINE). The model (`crates/machine-model/src/lib.rs::deliver_facts`) deduplicates with its own cursor, which `restart` does not clear (`restart`), so it does not exercise this. Proposed test: a scenario with host doubles that re-emit the batch after a simulated restart between commit and checkpoint; or a domain test applying `TurnStarted{X}`, `TurnEnded{X}`, `TurnStarted{X}` and checking the task does not read `Working`. Overlap: scope of the stalled-node recovery work (phase 2, `StreamEndedMidTurn`/contradictions): new evidence for them, not a fix of its own.

#### H-LIFE-2 · `finish_settled_deliveries` can refuse the command that settles a delivery with an open orchestrator case
What is claimed: it runs in the post-processing of **every** command (`crates/domain-rules/src/rules.rs::apply`; `apply` at `3fc0370ea`, unchanged by #536, which adds `reopen_requests_with_open_tasks` later in the same sequence) and its error aborts the command. Its filter (`crates/domain-model/src/lifecycle.rs::finish_settled_deliveries`) looks at `DomainState` predicates (`unanswered` excludes system cards and `blockers` excludes the orchestrator's, `crates/domain-rules/src/rules.rs`), but the aggregate's `finish()` refuses `Complete` if any card other than `Recovery` is left (`crates/domain/src/lifecycle/commands.rs::finish`). An orchestrator `Unheard` card (stopped-node case, created by `Unfinished` in `Delivered`, `crates/domain/src/lifecycle/commands.rs::await_ended`) passes the filter and makes `finish` fail.
Missing to confirm: a real sequence in which the delivery is settled (accepted or merged) with that case open and no node (`!wraps_up`): e.g. open case → the session dies (`RecordNodeEnd{Gone}`, which releases the execution and keeps the `Delivered` cards, `crates/domain/src/lifecycle/commands.rs::release_execution`) → the user accepts. If reached, `AcceptDelivery` (or the merge observation, or a command of another task that makes this one "completable") is refused with `lifecycle refused` until the orchestrator settles the case. Proposed test: a domain test with that sequence; assert the command that settles the delivery is accepted and the task ends or the case is withdrawn. Overlap: ORCH (`Answer` deadline) and phase 4 of the stalled-node recovery work.

#### H-LIFE-3 · The node list (`/runtime`) says "Busy" while the task says it waits
`from_lifecycle` (`crates/engine-ports/src/live_view.rs::from_lifecycle`) translates every `LiveState::Working(_)`, including `Working(Alondra(Answering|Starting|Delivering|Waking|Merging|Finishing))`, into `NodeState::Working`/`Busy`, while `Situation` reads it as waiting (`crates/domain-model/src/situation.rs::of_live`) and the doc says an Alondra step "is not work". Missing: confirm which screen shows the `/runtime` node state today (the Fleet screen is being retired). S3.

#### H-LIFE-4 · The task of F-LIFE-2 does not leave "Delivering" by itself
Missing: confirm in the engine that no loop picks up a `claude-bg` execution in `InputPending` of a `ThroughSdk` node (gate: `passes_gate_in` requires `admitted_through_sdk`; `obligation_watch`: `Requeue` only if `hosts().owns(agent)`).
**Status: CONFIRMED, then fixed with F-LIFE-2** (#552). `engine-sdk` `auto_launch::tests::a_task_reopened_with_its_node_kept_by_the_user_gets_a_new_execution_that_resumes_its_session` runs the real automatic-launch pass and the gate twice after the reopen. With the `ReopenTask` fix reverted, no loop starts anything: after both passes the task still has the kept node and its `claude-bg` execution, and the test fails on that host (`left: "claude-bg"`). With the fix, the gate starts a new SDK execution (generation 2) that resumes the original session.

### Docs that differ from the code
Differences between `docs/architecture/task-states.md` and the code:
1. "`Situation` in `crates/core`": it is in `crates/domain-model/src/situation.rs`.
2. Table "Who owes the next step": `Replan` is missing, and `obligation()` is not the only authority: `obligation_with` (`crates/domain-model/src/ownership.rs::obligation_with`) rewrites the obligation to `Answer`/`Replan` outside the aggregate.
3. Rule 3 ("a fact of the provider is never refused … only another execution, a repeated fact or a gap"): the aggregate refuses facts with correct stamp and cursor (`RepeatedTakeover`, `TakeoverUnanswered` without `Pending`, `ConnectionLost` with `Released`, `Ask` with an invalid reason, `TurnEnded` with `awaits` that includes itself, card id collision; `crates/domain/src/lifecycle/observations.rs::runtime_fact`, `runtime_fact`, `runtime_fact`, `runtime_fact`, `runtime_fact`), and `record_runtime_facts` aborts the whole batch on any of them or on `TakenOver` of a node that is closing (`crates/domain-model/src/lifecycle.rs::go_on_if_stranded`). Also, in production the aggregate never sees a foreign cursor or stamp: `event()` fabricates both, and the real protection is `current_sdk` (generation), the store's cursor and `turn_end_recorded`.
4. Rule 4 ("a caller never tries one variant of an event and falls back to another when it is refused"): `end_of_pause` tries `EndPause` and falls back to `Resumed` if refused (`crates/domain-model/src/node_machine.rs::end_of_pause`); `record_host_ended` tries `HostEnded` with `resume` through `sends()` before deciding (`crates/domain-model/src/lifecycle.rs::record_host_ended`, `sends`).
5. `Situation` precedence: the code has two steps the doc does not list (closed node → `Waiting(Slot)` before the lifecycle; delivered with node closing → `Delivered(Closing)` before the live turn) and shows `Cancelled` while a cancellation is still draining (`crates/domain-model/src/situation.rs::situation_with`, `situation_with`).
6. Item 14 ("The model test … no known gaps"): the model does not cover interrupt/`ForceStop`, reopen, host release and recovery, `InputDropped`, `Unprompted` turns, held plan review, work after the merge, Codex (M-LIFE-14). F-LIFE-1 and F-LIFE-2 are outside what it checks.
7. Deadlines/timers: see F-ENGINE-5 (already recorded by ENGINE); not duplicated here.
8. The aggregate has branches production never reaches (`Progress::Dependency`, `DeliveryGate::Blocked/AwaitingMerge`, `RetireReleasedExecution`, `ConnectionLost`, `ResourceReleased`, `EffectAccepted/Observed`, `Notification`, `PlanApproved`, `Event::Ask`): the doc and the tests describe a bigger machine than the one that runs.

**Status: fixed** in #624 (group G12), each checked again at `b479c4f7c` before the change, where all eight still held:
1. `task-states.md` places `Situation` in `crates/domain-model/src/situation.rs`, computed in the `ReadIndex` from the
   lifecycle, the row and the listed cards; icons, detail lines and header counts read it (`classify`,
   `activity_counts`), so the old note that some views still read the old state is gone.
2. The obligation table has `Replan`, and says that `Situation` and the clock read `obligation_of`, which adds
   `Answer` (a delivery sent back while its node waits on the orchestrator) and `Replan` to the lifecycle's.
3. Rule 3 now says the generation, the store's cursor and `turn_end_recorded` turn down facts about another
   execution or already recorded, and names the facts the aggregate refuses and that one refusal refuses the batch.
4. Rule 4 names the two callers that still ask the aggregate before choosing an event (`end_of_pause`,
   `record_host_ended`). Making them single-event is not part of G12.
5. The precedence lists the closed node, the closing delivery, the unlisted card and the cancellation winding down.
6. The model test lists what it does not drive (M-LIFE-14) and no longer claims «no known gaps».
7. The deadlines section lists the two deadlines of the policy and every engine timer outside it (F-ENGINE-5).
8. «Where the result differs from the plan» lists the unreachable branches. Re-checked: `ResourceReleased` is now
   emitted by the Codex normalizer, and `WaitForDependencies`/`DependenciesLanded` are recorded since #553 but only for
   a task that has not started, so `Progress::Dependency` (a started task that waits) is still unreachable, as are
   `PlanApproved`, `BlockDelivery`, `DeliveryUnblocked`, `MergeObserved`, `DependenciesResolved`,
   `RetireReleasedExecution` and `Event::Ask`. Removing them is not part of G12.

### M-LIFE-15 · Task stages (`TaskStages`, added by the stages phase)

```toml state-machine
id = "M-LIFE-15"
code = ["crates/domain-model/src/stages.rs::TaskStages", "crates/domain-rules/src/stage_rules.rs::begin_stage_handover", "crates/domain-rules/src/stage_rules.rs::record_plan_approval", "crates/engine-sdk/src/provider_transition.rs::request_stage"]
truth = ["sqlite:task_stages"]
```

- **Kind**: explicit, product. A task is no longer one agent: a task the orchestrator creates with
  `stages: {staged: true}` is worked by successive executions, each a new agent instance with the
  role (`ExecutionRole ∈ {Author, Implementer, Validator}`), model and account of its stage, one at
  a time, in the same worktree and PR. A task without stages keeps one execution with no role, as
  before.
- **Components**: `staged` × `reason` (the orchestrator's choice, shown on the task) × `selections`
  (the selection each role starts with, kept apart from `Task.selection`: what the user chose by
  hand holds in every role, the role's profile fills the rest) × `handover: Option<StageHandover{to,
  cause, transition, attempts, refused}>` × `approvals` (every plan the user approved: card,
  revision, generation, role; at most 32) × `runs` (every execution: generation, agent, role,
  provider, account, model; at most 64) × `trial_arm` (the arm of the implementer trial the task
  took, M-LIFE-19; set once, never cleared) × `returned` (a task without stages whose delivered work
  came back owes a new session: set by `return_to_implementer`, cleared when a turn starts,
  `turn_began`, or by its next final result).
- **Moves**:

| From | Event [guard] | Result |
|---|---|---|
| no runs | `RecordTaskStages` [system, before the first node starts, a selection for every role iff staged] | `staged`, `reason`, `selections` set |
| any | `AdmitExecution` | a run with `next_role()` (the handover's role, else the current one, else `Author` for a staged task); a handover to that role ends |
| role `Author`, no handover | the user approves a plan (`AnswerQuestion` with `approve` on a `Hold::Plan` card) | approval recorded; `handover = Implementer`; the input the implementer starts from is queued (`Told`), so the author's turn ends on it; the author's decision is `HandedOver` (Claude is denied with `HANDED_OVER_PLAN`, Codex settles without a new turn) |
| any other role, or no stages | the same approval | approval recorded only; the decision is `Allow` |
| handover due (`transition = None`, not `refused`) | `BeginStageHandover` [system, stamp matches, no pending selection, the role's selection allows the target] | `selection` = the role's, `pending_selection` = target, `transition` set |
| the same | `BeginStageHandover` with `trial_arm` [the arm is `trial_arm_due` now, else `stale_trial`; the target runs the arm's model and effort] | as above; a task without `trial_arm` takes it and the trial's `taken + 1`; a task that already holds it (a return to the implementer) keeps it and counts nothing |
| handover with `transition` | `StageHandoverFailed` naming it | `transition = None`, `attempts + 1`; `refused` once `attempts = 3`, or at once when the start is refused for good (`REFUSED_STARTS`). A start that waits for an account (`WAITS_FOR_ACCOUNT`) records nothing: the change stays begun |
| handover due, the task has no execution, no deferred or refused move and no open start problem | `StageHandoverFailed` with no `transition` and `refused`, with its `StageStartRefused` start problem | `attempts + 1`, `refused` |
| handover `refused` | the user answers `retry` on its `StageStartRefused` start problem | `attempts = 0`, `refused = false` |
| role `Implementer` or `Validator`, no handover | the user asks for changes on the delivered work, Alondra finds conflicts, or its merge fails (`return_to_implementer`) | handover to a new `Implementer` (`WorkReturned`), also when an implementer delivered it |
| no stages | the same | `returned`; no handover |
| `returned` | a turn starts, or the agent presents a final result | `returned = false` |
| any handover | the task is cancelled (`DomainState::cancel`) | `handover = None`; a handover whose `transition` had started also drops the task's `pending_selection` |
| handover due, the task continued by a live task (`DomainState::not_continued`) | `BeginStageHandover` | refused with `task_continued`: no new agent takes a task whose work its continuation holds |
| handover not `refused` (due, or begun) | `RecordHostLost` (the closed host of the task that hands over, as when no account has room for the change) | no state changes: no stopped-session card and no pause; the change of role is what the task waits for, and `provider_transition::pass` starts it once an account has room (`DomainState::record_host_lost`) |
| a stopped-session card (`SystemCard::HostLost`, answered by `RETAKE`) is open | an open start problem on the same task | no transition: the card is folded away from Waiting for You (`folded_into_start_problem`, through `grouped_away`) so the user sees one problem card; the task's lifecycle still holds it, `close_host_lost_card` closes it when a host runs the task, and it shows again once no start problem is open |

- **Engine**: `provider_transition::pass` starts every due handover (`request_stage`: account and
  model through `select_account` with the role's selection; with the due trial arm's model and
  effort instead when `trial_arm_due` names one and an account can run it, else the role's
  selection and no arm) as a `Kind::Stage` selection change (M-ENGINE-7). A `stale_trial`
  refusal is only logged: the handover stays due and the next pass picks the arm again. While the task owes a role its current execution does not play
  (`owes_role_change`), no input reaches that execution and nothing relaunches or retakes it. A
  handover whose cause renews the execution (`HandoverCause::renews`: `ValidatorRetry`,
  `WorkReturned`, `HeadMoved`) is owed by an execution of the same role too
  (`StageHandover::owed_by`), so every round starts in a new session. A task without stages that is
  `returned` starts its next input in a new session from the task's records
  (`session_refresh::refresh`, a `Kind::Refresh` change with `Anew::WorkReturned`), whatever its
  provider; inside a round answers, finished waits and command outcomes reach the session that works.
- **Roles and tools**: `ExecutionRole::allows(RoleTool)`. The author plans and never registers,
  presents or declares work after a PR; the implementer does all but `record_verdict`; the
  validator never plans, registers a PR or records a verdict. Only the implementer says its work is
  ready (`ready_for_validation`); only the validator records a validation or ends its round
  (`record_validation`, `end_validation`, M-LIFE-17). A refused call is
  `role_forbids_tool` with the tool as subject and what the role does instead; a plan its role may
  not send, or the author's plan after its approval, is denied by policy without a card.
- **Persistence and restart**: the whole record is one JSON row of `task_stages`, written by the
  commit that changes it and read with the task; a task without a row has no stages. The handover
  survives a restart: its selection change resumes from its journal (M-ENGINE-7), or, aborted, the
  next pass starts it again.

### M-LIFE-16 · Task specs (`TaskSpecs`, added by the specs-in-the-plan phase)

```toml state-machine
id = "M-LIFE-16"
code = ["crates/domain-model/src/specs.rs::TaskSpecs", "crates/domain-rules/src/rules/spec_rules.rs::propose_specs", "crates/domain-rules/src/rules/spec_rules.rs::approve_plan_specs", "crates/domain-rules/src/rules/spec_rules.rs::record_specs_written", "crates/domain-rules/src/rules/spec_rules.rs::record_specs_unwritten", "crates/domain-rules/src/rules/spec_rules.rs::request_spec_change", "crates/domain-rules/src/rules/spec_rules.rs::propose_amendment", "crates/domain-rules/src/rules/spec_rules.rs::settle_spec_card", "crates/engine-sdk/src/spec_writes.rs::write_due", "crates/domain-rules/src/rules/requested_changes.rs::ask_requested_change", "crates/domain-rules/src/rules/requested_changes.rs::send_requested_changes", "crates/domain-rules/src/rules/requested_changes.rs::take_dropping_requested_changes", "crates/domain-rules/src/rules/spec_edit_rules.rs::save_spec_edit", "crates/domain-rules/src/rules/spec_edit_rules.rs::apply_spec_edit", "crates/domain-rules/src/rules/spec_edit_rules.rs::discard_spec_edit", "crates/domain-rules/src/rules/spec_edit_rules.rs::take_discarding_spec_edit"]
truth = ["sqlite:task_specs"]
states = "crates/domain-model/src/specs.rs::AmendmentState"
variants = ["Requested", "Proposed", "Approved", "Rejected"]
terminals = ["Approved", "Rejected"]
initial = ["Requested", "Approved"]
transitions = ["Requested -> Proposed", "Proposed -> Approved", "Proposed -> Rejected"]
```

- **Kind**: explicit, product. In a project whose `alondra.toml` turns specs on, the specs of a
  task in stages go with its plan and change afterwards only through the user's approval
  (`docs/architecture/specs.md`, "Specs in a task"). A task in a project without specs has none of
  this record.
- **Components**: `draft: Option<SpecDraft{level, files, check, revision, edited}>` (the author's
  proposal, as the user edits it on the plan's card) × `approved: Option<ApprovedSpecs{card,
  revision, level, mode, files, before, dirs, parts, unwritten}>` × `amendments` (each with its
  `AmendmentState` and Alondra's reading of it, `check`) × `proposed_decisions` (lasting decisions waiting on their own card) ×
  `decisions` (the user's answer on each decision, with their words) × `settings: Option<SpecProblem>`
  (why the worktree's `alondra.toml` cannot be read, when Alondra last found it could not). `requested: RequestedChanges`
  (the changes the user asked of the agent on an element of the waiting plan or final delivery, each
  tied to its element with the element's title, until they are sent together or dropped; at most
  `MAX_REQUESTED_CHANGES` per task, a single list because a task's plan and delivery never wait at
  the same time) ×
  `edit: Option<UserSpecEdit{version, files, user_id, saved_at}>` (the user's edit of the specs
  that is not applied: per file the whole new text and the fingerprint of the text it started from,
  at most 64 files of 128 KiB; dropped when the task ends) ×
  `write_failure: Option<String>` (why the last write of `unwritten` failed). Each
  reading (`draft.check`, an amendment's `check`) also holds `kept`: per component the changed specs
  touch, its boundary and up to `MAX_KEPT_SPECS` of its other specs; approving copies it to
  `approved.kept`, a later reading replacing a component's entry, so no screen reads the worktree
  for them.
- **Moves**:

| From | Event [guard] | Result |
|---|---|---|
| no approved specs, no plan card open | `ProposeSpecs` [the task's author, the task has stages, Alondra's reading of the worktree with them is clean] | `draft` replaced |
| `draft`, plan card open | `ReviseSpecs` [the user, `expected` is the draft's revision, the reading is clean] | `draft` replaced, `edited`; a decision taken out is answered `Rejected` |
| any | `RecordSpecSettings` [system] | `settings` set or cleared |
| `draft` | the user approves the plan [`settings` none, the draft reads clean] | `approved` = the draft with its decisions accepted, `unwritten` = its paths in a committed project; each decision answered `Accepted` with the user's words; `draft` none |
| `unwritten` not empty | `RecordSpecsWritten` [system] | each path whose written fingerprint is that of the approved content leaves `unwritten`; the working execution is told once what the user approved (the last approved change of each path and each decision accepted on its own card, with the user's words) and to commit the files, unless a change of role is owed and not started (its packet says it); once it started, the message waits for the new execution after its packet |
| `unwritten` not empty | `RecordSpecsUnwritten` [system, a reason not recorded yet] | `write_failure` = the reason; the files are no longer a step under way (`TaskSpecs::being_written`), and the working execution is told once which files are missing and why, unless a change of role is owed and not started, whose packet says it. Cleared once every file is written or something else is approved |
| `approved`, role `Implementer`, no amendment `Requested`, no handover, `unwritten` empty | `RequestSpecChange` | amendment `Requested`; handover to `Author` (`SpecChangeRequested`). With `unwritten` not empty it is refused `specs_unwritten`, as `ReadyForValidation` is (also when the daemon stamps it): the agent ends its turn and the write tells it |
| amendment `Requested`, role `Author` | `ProposeAmendment` [clean reading] | `Proposed`, its `system:spec_change` card raised; handover to `Implementer` (`AmendmentProposed`) |
| amendment `Proposed` | the user answers its card `approve` / `reject` | `Approved` (merged into `approved`, its paths `unwritten` in a committed project; told by `RecordSpecsWritten` once they are written, or at once when nothing is owed to the worktree, as in a project that keeps its specs in Alondra; either way not while a change of role is owed and not started, whose packet says it) / `Rejected` (the working execution told once, with the user's words, unless a change of role is owed and not started) |
| any | `ProposeDecision` [the author or a task without stages, decisions on, clean reading] | `proposed_decisions` + its card |
| a proposed decision | the user answers its card | `Accepted` (its file and every superseded one joins `approved`) or `Rejected`, with the user's words |
| the plan or the final delivery waits | `AskRequestedChange` [the user, the task is active, a new change id, the text is not empty and at most `MAX_REQUESTED_CHANGE_CHARS`, fewer than `MAX_REQUESTED_CHANGES` held] | the change joins `requested`; asking the same id again is refused `duplicate` |
| a change in `requested` | `EditRequestedChange` / `RemoveRequestedChange` [the user, the change is held] | its text replaced / it leaves `requested`; one already sent or removed is refused `not_found` |
| the plan or the final delivery waits, changes in `requested` | `SendRequestedChanges` [the user, every id is still held] | the listed changes leave `requested` and go as one numbered text: the plan's `request_changes` answer, or the delivery's feedback `Changes`; a second send of the same ids is refused `already_sent` |
| the plan or the final delivery waits, changes in `requested` | the user approves the plan, accepts the delivery, approves its plan or merges one of its PRs | refused `requested_changes_unsent` while any are held; the same command inside `DroppingRequestedChanges` clears `requested` and does it |
| changes in `requested` | Alondra would merge on its own | it does not: `AuthorizeMerge` and the claim of its own authorization are refused until they are sent or removed |
| a new proposal while changes are held | `ProposeSpecs` / `ReviseSpecs` | each change whose spec, scenario or decision the proposal no longer holds is marked `orphaned`, and unmarked when it holds it again; it is still listed, edited and removed |
| a task over | any | `requested` cleared |

- **Engine**: `provider_transition::pass` first records what each concerned task's `alondra.toml`
  says (`spec_writes::note_settings`), then writes every owed file into the worktree of each task
  no agent works in (`spec_writes::write_owed`, which first makes again a folder released while the task rested: no execution, or one with no turn, no own work, no
  decision it waits on and no input already handed to its host, `source_inputs_unoffered`). While
  files are owed and the agent rests between turns, its SDK owner hands it nothing
  (`spec_writes::holds_inputs`), so a message queued at the turn's end (the reminder that it ended
  empty) never overtakes the write; a write that failed records why (`write_failure`) and releases
  the hold, and each pass tries again. A change of role does not start while files are being
  written; after a failed write it does, so the task never stands still, and its packet says which
  files are missing and why, and where every change of
  the specs stands (`stage_packet::spec_packet`).
- **Mockups**: a file of a proposal holds text or a kept mockup (`SpecContent`). Alondra keeps the
  bytes in `files/images/<sha256>` before the command that records them (`spec_checks::keep_mockups`,
  from a worktree file for an agent, from an upload for the user's edit) and what an agent says of a
  mockup is cleared. The record is the truth of which bytes are meant and the copy is read only
  while it matches that fingerprint; retention keeps every copy the specs or validation of an open
  task name (M-GH-13). A copy removed by hand leaves its file in `unwritten` with the error logged.
- **Delivery**: a final delivery is refused (`specs_differ`) when the branch holds a spec file
  changed from where it leaves its base without the user's approval, or an approved one otherwise
  than approved, where every approved text file is compared by lines (`crates/domain-model/src/specs.rs::drift_by_lines`):
  Alondra merges what the file held on the base branch before the proposal, what the user approved
  and what the base branch holds now, and the delivered file must be that result; a mockup is
  compared by its bytes; an approved file held exactly as its base has it is refused, as missing, only while
  `crates/engine-ports/src/spec_reading.rs::ApprovedFiles::owed` says so (the change still applies, no
  pull request of the task carries it, and the task did not end them all with one merged); a worktree at a
  pull request the delivery leaves out is not read; `spec_settings_unreadable` when the settings cannot be read
  (`crates/daemon-server/src/spec_checks.rs::delivery_refusal` reads each worktree and
  `crates/domain-model/src/delivery_validation.rs::specs_delivery_refusal` decides). This check runs
  before the domain's guard, so while a decision about the specs waits (`Task::spec_change_open`)
  it refuses `spec_change_open` itself and reads nothing: the files of a drafted change on the
  branch are never refused as `specs_differ` while the user decides.
- **Persistence and restart**: the whole record is one JSON row of `task_specs`, written by the
  commit that changes it. The requested changes are part of that row, so the ones not yet sent survive a restart and a client that reconnects; none is decided by time. A write cut by a restart is done again on the next pass: the files are
  written whole, and only their fingerprints clear them.

- **The user's edit**: only the user saves, applies and discards it; `version` refuses a write over
  another client's. While it waits the plan is not approved, a delivery is taken as good only by
  discarding it in the same command, and Alondra does not merge on its own. It is refused with errors
  in Probata's reading of it. Applying while the plan
  waits changes the draft; afterwards it is an amendment born `Approved`, with `by_user`, and it
  stops an open validation round, retires the question of a validation that could not succeed and
  withdraws a delivery and its merge authorizations. It is also
  refused while the agent drafts or waits on a change of the specs, while it changes the plan,
  while a merge is under way, and when a file it changes is not the one it started from.

### M-LIFE-17 · Rounds of validation (`ValidationRound`, added by the validation phase)

```toml state-machine
id = "M-LIFE-17"
code = ["crates/domain-model/src/validation.rs::TaskValidation", "crates/domain-rules/src/rules/validation_rules.rs::ready_for_validation", "crates/domain-rules/src/rules/validation_rules.rs::end_validation", "crates/domain-rules/src/rules/validation_rules.rs::end_round_of_closed_pr", "crates/domain-rules/src/rules/validation_rules.rs::settle_validation_card", "crates/domain-model/src/delivery_validation.rs::delivery_check", "crates/domain-model/src/delivery_validation.rs::hold_unvalidated_delivery"]
truth = ["sqlite:task_validations"]
states = "crates/domain-model/src/validation.rs::RoundState"
variants = ["Requested", "Validating", "Interrupted", "Failed", "Delivered", "Blocked", "Stopped"]
terminals = ["Failed", "Delivered", "Blocked", "Stopped"]
initial = ["Requested", "Validating"]
transitions = ["Requested -> Validating", "Validating -> Interrupted", "Interrupted -> Validating", "Validating -> Failed", "Validating -> Delivered", "Delivered -> Validating", "Validating -> Blocked", "Requested -> Blocked", "Interrupted -> Blocked", "Delivered -> Blocked", "Requested -> Stopped", "Validating -> Stopped", "Interrupted -> Stopped"]
```

- **Kind**: explicit, product. In a project with specs, the implementer of a task in stages never
  delivers work the spec engine still lists as not validated: it says the work is ready, and a new
  execution in the validator's role checks it (`docs/architecture/specs.md`, "Validation of a
  task"). A round is one such check of one commit.
- **Components**: `number` × `head` (the commit it validates: the implementer's, one its pull
  request received after the delivery, or the one the validator's worktree moved to by bringing in
  only its base) × `implemented` (the commit the implementer handed over;
  only the specs' ledger and the done-check's `.musts/ledger/` may change between it and a validator's delivered commit) × `pr` (the pull request it validates: the one its agent named, or the open one at `head`; a round
  stored without it is of the open pull request at its commit) × `items` (each
  validation the engine lists on `head`, M-LIFE-18) × `scope` (files the branch changed outside the
  task's components) × `state` × `generation` (its validator's execution) × `findings` × `retried` × `returned` (the second validator could not run it either and an implementer took the work: once per task).
  The task keeps `records` (what validators recorded, by subject, kind and fingerprint), `failed`
  (rounds sent back in a row), `exhausted` (the card that asks the user), `delivered` (what each
  validated delivery showed of its specs) and `readings` (what Alondra read of each commit the task
  delivers, below). `ReadyForValidation` carries `unpassed`: the suites (`<component>/<suite>`) whose
  ledger entry on its commit holds no pass at their current fingerprint, every one at once, stamped
  by the daemon from the engine's report of that commit (`crates/daemon-server/src/validation_checks.rs::stamp_with`) and
  never taken from the agent. A repeated failure is not stored: `DomainState::repeated_failures`
  (`validation.rs`) derives it on each call from `rounds`, `records` and the task's cards, the
  scenarios unmet in two `Failed` rounds, the later one the last, while no change of specs was
  decided and no question of the agent answered after that round ended; rounds saved by an earlier
  build count the same, and nothing is migrated.
- **Moves**:

| From | Event [guard] | Result |
|---|---|---|
| no open round | `ReadyForValidation` [the implementer of a staged task (any other role of a task in stages is refused `role_forbids_tool`, or `validation_needs_stages` without a role), no handover, no open change of specs, no approved file `unwritten` (else refused `specs_unwritten`, also when the daemon stamps it), no decision card, a commit, no repeated failure (else refused `repeated_failure`, naming each scenario and its two rounds), `unpassed` empty (else refused `suites_not_passed`, naming every suite without a pass and the command that runs and records it; the agent runs them before a validator starts), items not empty] | `Requested`; handover to `Validator` (`ReadyForValidation`). The items are what the delivery of that commit needs: what the engine finds not valid there, nothing more. A result the ledger holds valid counts whoever recorded it, and the ledger is never compared with the base. The files the branch changed, for the round's scope and the files no spec covers, are counted from the base that delivery compares it with (`validation_checks::branch_base`): with an open pull request of the task, where the commit leaves the tip GitHub reports for that pull request's base branch, read before the command is stamped (refused `base_missing` when the worktree lacks it, and no round opens); until GitHub reports it, the head of the open pull request the task is stacked on when its pull request targets that task's branch, else the default branch; without a pull request, the default branch, as a worktree's delivery reads it |
| no open round | `ReadyForValidation` [the agent of a task without stages whose specs the user approved, or that works in a project with specs: it has a round already, Alondra read a commit of its pull request as a project with specs (`Task::validates_itself`), or the daemon stamped the call with the commit of its worktree, which it does only when the spec engine reads it as a project with specs, before any delivery as after (a commit it reads without specs is refused `specs_disabled` by `validation_checks::stamp_with`; when none of these holds, refused `validation_needs_stages`); no approved file `unwritten` (else refused `specs_unwritten`, also when the daemon stamps it), a commit, no repeated failure (else refused `repeated_failure`), `unpassed` empty (else refused `suites_not_passed`), items not empty] | `Validating` at once, with that agent's generation: it validates its own work, and no handover follows; the answer's `notice` says so and tells the agent not to end its turn (`crates/daemon-server/src/domain_api.rs::own_round_notice`; a task in stages is told to end its turn for the validator) |
| any | `ReadyForValidation` [the commit is in the history a merged pull request of the task, or of a task it continues, merged (`spec_reading::merged_in`, by git ancestry)] | refused `nothing_to_validate` naming the pull request; no round opens |
| no open round | `ReadyForValidation` with `pull_request` [an open pull request of the task (else refused `pr_not_open`), of its own repository (else `pr_of_other_repository`), whose branch or commit a worktree of the task has checked out (else `commit_not_checked_out`); then the guards of the two rows above] | as above, on the commit of that worktree (`spec_reading::worktree_of_pr`), with `pr` set. Its results are read there, and the answer to `RecordValidation` names that `worktree` when it is not the task's own, so the node's MCP server writes the ledger entry from it |
| `Validating` | `ReadyForValidation` with the `pull_request` of another pull request than the round's [a task without stages, no item left (else refused `validation_open`, naming each)] | `Blocked` with findings that name the next pull request, keeping its records, and a new round opens as above |
| `Requested`, `Interrupted` | a run in the validator's role is admitted, or its host is taken over | `Validating` with its generation; incomplete items owed again |
| `Validating` | the validator's host is lost | `Interrupted`; what it owed is `Incomplete`, what it recorded stays; the lost host's own path follows |
| `Delivered`, or `Validating` on merged work | `RecordValidation` [`DomainState::merged_work_round`: a task in stages in the validator's role, no handover, no pull request open and one merged] | the record applies at the commit the validator's worktree is on; an `Unmet` one takes a `Delivered` round back to `Validating` |
| `Delivered`, or `Validating` on merged work | `EndValidation` [`merged_work_round`] | `Failed` with an item `Unmet`, else `Blocked`, with the findings and without counting; the standing delivery stops standing, the work declared for after the merge is cleared, and a handover to `Implementer` (`ValidationFailed` or `ValidationBlocked`) asks for a new pull request (`stage_packet::validation_packet`). No card is raised |
| `Validating` | `EndValidation` [an item `Unmet`] | `Failed`; `failed + 1`; handover to `Implementer` (`ValidationFailed`), or at the third the `system:spec_change` card `ValidationExhausted`; a task without stages tells the same agent what is unmet instead of any handover |
| `Validating` | `EndValidation` [no item `Unmet`, `head` ≠ `implemented`] | `Failed` without counting; handover to `Implementer` (`ValidationFailed`): the commits the pull request received after the implementer's are the implementer's to take |
| `Validating` | `EndValidation` [no item `Unmet`, none owed, `head` = `implemented`] | `Blocked` with the findings, without counting: every validation is met and something outside the specs keeps the work from being delivered (the findings say what; Alondra never reads them to decide). Handover to `Implementer` (`ValidationBlocked`); what the validator recorded keeps counting, so the implementer delivers itself when the engine lists nothing after its update. A task without stages tells the same agent to fix it, commit and call `ReadyForValidation`, which opens a new round on that commit when it lists something and refuses `nothing_to_validate`, the cue to deliver, when it does not. That is also how the agent leaves a round after changing its work past the round's commit for a reason outside its specs: `ReadyForValidation` while its round is `Validating` is refused `validation_open` with that way out |
| `Validating` | `EndValidation` [no item `Unmet`, some owed] | `Interrupted`; handover to a new `Validator` (`ValidatorRetry`, which a validator owes too) and `retried`; already retried and no round of the task `returned` yet, `Blocked` with `returned` and the findings, without counting: handover to `Implementer` (`ValidationBlocked`) with what stayed unrun still owed, a task without stages tells the same agent instead; already retried and a round of the task `returned` before, the card `ValidationStuck`. While that card of the round waits for its answer (`exhausted`) the call is refused `validation_stuck`; once the user answered it, the round ends `Blocked` with the findings instead, handover to `Implementer` (`ValidationBlocked`) or, without stages, the same agent is told to fix it, and no new card is raised |
| `Validating` | `RecordValidation` [the validator's worktree is on a commit that brought in files from the base and differs from `implemented` only by those and the ledgers, as the delivery compares them (`validation_checks::followed`)] | `head` becomes that commit, `implemented` unchanged; the fingerprint is read there and the item of the record takes it; `items` are not listed again, since that commit's ledger may already hold them; then the record applies. A commit with any change of the validator's own is never followed |
| `Validating` | `RecordValidation` [otherwise] | `items` become what asking for validation lists on `head` as Alondra read it, keeping the state of an item at the same fingerprint; what the engine no longer lists leaves the list (`Running` otherwise), then the record applies |
| `Validating` | `PresentResult` final by the validator [the delivery guard admits it] | `Delivered` |
| `Requested`, `Validating`, `Interrupted` | `ObservePrState` Closed, not merged [the pull request is the round's `pr`, is at `head` or `implemented`, or was the last open one of the task's repository] | `Blocked` with findings that name it, without counting; a `Running` item is `Incomplete`. In a task in stages, a validator on it or coming for it is replaced by an `Implementer` (`ValidationBlocked`) |
| `Delivered` | the delivery is withdrawn because its pull request moved (`validated_head_moved`) [a staged task in the validator's role, no handover] | `Validating` on the new head with no `generation`, `implemented` unchanged; handover to a new `Validator` (`HeadMoved`), which the validator that delivered owes too: the new one validates again what changed, or ends the round when the commit changed anything but the ledger. A round `Validating` with no `generation` is no validator's to record or end (`open_validation_round`) until the new validator is admitted (`validation_admitted`) |
| no open round | Alondra delivers the task's open pull request for its node [the guard finds what the engine lists as not valid on the pull request's commit] | a new round `Requested` on that commit with those items; handover to `Validator` (`ReadyForValidation`); nothing reaches the user |
| `Delivered` | the user asks for changes, the PR has conflicts, or its merge fails | handover to a new `Implementer` (`WorkReturned`, M-LIFE-15); without stages the task is `returned` |
| a decision card | the user answers `stronger` / `change_specs` / `validate_again` / `cancel` | the implementer takes the author's selection / an amendment `Requested` for an author / a new validator / the task is cancelled; `failed = 0` |

- **Readings**: what Alondra read of one commit of the task with git and the spec engine
  (`CommitReading`): whether the project uses specs there, what the engine lists as not validated
  (each at its fingerprint), its problems, the files other than the two ledgers (the specs' and `.musts/ledger/`) changed
  since the `implemented` of the last round of that commit's pull request
  (`DomainState::round_handing_over`; the task's last round when that pull request is not known or, in
  a task in stages, had none), and the spec files (specs, boundaries, decisions, `alondra.toml`)
  it holds otherwise than its base or the user approved them, read on that commit whatever it says
  of specs, so a branch that turns specs off reads as such. What a reading stored by an earlier
  version kept of the ledger of the branch (`ledger`, `stray`) is ignored when it is read. Every reading names the base it was
  compared with: a commit whose base cannot be read is not read at all, and only a reading that
  says why a commit could not be read has no base (`RecordCommitReading` refuses any other). A pull
  request's commit is compared with where it leaves `tip`, the commit GitHub reports the pull
  request's base branch at (`baseRefOid`), which the reading names too; never with the
  repository's own references, which the agent can move. It also names the base branch GitHub
  reported for the pull request and the repository's default branch. Git reads them with replacement
  objects, grafts and the cached commit graph ignored. Facts only, recorded by the system command `RecordCommitReading`
  (full commit shas, bounded; the latest reading of a commit wins, at most 16 kept). The daemon reads
  the commit of every open pull request the delivery carries and its worktree's HEAD before each final
  `PresentResult` (`crates/daemon-server/src/validation_checks.rs::read_delivery`, within the delivery
  review's git limit; when the limit passes the read keeps running and keeps the files it read in memory, so the refusal `worktree_check_timed_out` says to send the same call again, which finds most of it read); the GitHub loop reads the commits of a held
  delivery (`crates/engine-github/src/domain_github.rs::read_held`). A commit of a project whose specs Probata reads is
  read again on each of those rounds while what Probata says of it may still change without a new commit
  (`CommitReading::may_change`: checks owed, problems, results origin lacks, or origin's ledger unread), so a result
  recorded or shared since is seen; each call that reading makes to the remote is bounded
  (`crates/system/src/probata_reading.rs::LEDGER_FETCH_LIMIT`), and a ledger origin did not give keeps the delivery
  held for the next round, as an unread commit does. Every open pull request of the task is
  read, except those stacked above the ones a final `PresentResult` names by their commit
  (`crates/domain-model/src/checks.rs::left_out_prs`); a pull request of another repository is read in the task's worktree of that repository
  (`crates/engine-ports/src/spec_reading.rs::root_of`) and its reading names that repository. A node's
  delivery is refused when the task has no such worktree (`pr_repository_unreadable`) or Alondra cannot
  read a commit (`worktree_unreadable`). A node names a worktree of another repository it made itself
  in `register_pr`'s `worktree`: the daemon checks it with git
  (`crates/daemon-server/src/validation_checks.rs::stamp_named_worktree`: a linked worktree, never the
  main checkout, pushing to the pull request's repository, on its branch) and the domain records it as
  the task's in the same command, unless another task holds it (`pr_worktree_refused`). Of another repository only its suites are asked, when its commit
  turns specs on (`suites_not_passed`), and specs the engine cannot read there refuse it. For a
  held delivery is recorded as a reading whose problem says why, a task without a worktree left
  included. A pull request GitHub does not answer for (a failed read, a rate limit, no base commit
  reported) is not read: no reading is recorded and the next GitHub round reads it again, so the
  node is never sent to revalidate for a read that failed outside the commit. For a task that is not gated (no stages, no approved specs) only its pull requests' commits are read, and one Alondra cannot read is skipped until a reading of its commits shows a project with specs (or it has a round): from then on it is read like a gated task's, and one it cannot read refuses the delivery (`worktree_unreadable`), so a delivery never waits on a commit nobody can read. No remote the agent can change decides what is read.
- **Delivery guard**: the lifecycle records a delivery of a task in stages (`Presented`, M-LIFE-1)
  only through `DomainState::decide`, which asks `delivery_check` first: the one guard, whoever
  delivers. The commits it checks are the heads of the delivery's pull requests, or, without one,
  the worktree's last reading. In order: `spec_change_open` (a decision about the specs waits: a
  requested or proposed change of them, or the card that asks the user how the task goes on once
  its validation could not succeed, `validation.exhausted`; nothing is read, delivered or sent back
  to anyone until it is decided, so an unread commit or a commit Alondra could not read does not
  wake the node while the decision waits);
  `invalid_input` on `interaction_id`, checked before every one of these, when a node's `PresentResult` carries the id of a card Alondra already stored, withdrawn or not: the daemon answers a stored delivery as already recorded without reading its commits, so the id could only end in `validation_unread` on every send (a true replay is answered by the store's receipt before the rules run);
  `validation_unread` (a commit without a reading, also for a task that is not gated once its readings or a round show it works in a project with specs: Alondra reads the commit before it delivers it);
  `validation_unread` also for a pull request's reading without `tip` or read for a base branch
  other than the pull request's current one; `pr_base_unexpected` (a pull request of a task in
  stages targets neither the default branch, nor the branch of the task it is stacked on, nor that of
  another open or merged pull request of its own in the same repository, also
  refused by `RegisterPr` once the default branch is known); a pull request whose base changes
  withdraws the delivery and invalidates its merge authorization like a new head, and
  `ClaimMergeAuthorization` asks the same guard again before a merge; `commit_on_base` (a pull
  request's commit is its own base: already on the base branch); `specs_differ` (a delivered
  commit holds spec files otherwise than its base or the user approved them, turning specs off
  included, each named with its pull request, or no pull request of the task carries an approved one); `files_without_spec` (a delivered commit changes files no boundary names and no `ignore`
  pattern matches, in every task of a project with specs); `validation_required` also for a task
  that is not gated (no stages, no approved specs) when the reading of its pull request's commit,
  made as a project with specs, lists anything the engine finds not validated: it is what the
  repository's own check of specs would refuse, and that agent validates it itself
  (`DomainState::not_validated`); a project without specs, and a commit that lists nothing, are not
  affected; then for each commit of a project with specs, `validation_required` (implementer) or `validation_pending`
  (validator) when the engine lists anything there (a result the ledger holds valid counts whoever
  recorded it, and a ledger file no check explains blocks nothing), and, for a validator, `changed_after_validation` when anything but the ledger changed
  after `implemented` (`validation_unread` when its reading counted from another commit); then the
  open round someone is on (`Task::round_awaiting_validator`: a validator works on it or a handover
  to one is pending; without stages, only `Validating`, since the agent is its own validator, so an
  `Interrupted` or `Requested` round nobody will take holds nothing, stored ones included):
  `validation_open` (someone else delivers), `validation_unmet` / `validation_pending` (its items); then, for a
  commit Probata read, `ledger_unread` and `ledger_not_shared` (what `origin` does not give or lacks). A node's `PresentResult` is refused with that code: the refusals about commits come
  before its other checks, the ones about the round after its checklist, and `decide` asks the
  same guard again before it records the delivery. Alondra delivering the open pull request for the node
  (`settle_open_pr`, `AdoptOpenPr`) never delivers what the guard refuses
  (`hold_unvalidated_delivery`): an unread commit holds the delivery (`OpenPrPending::Deliver`) until
  the GitHub loop reads it and settles it again; what the engine lists as not valid opens a round for a
  validator (a task without stages is told the refusal instead, and no round or handover follows); code after `implemented`, spec files changed without approval, a commit already on
  its base and a commit Alondra could not read go back to the implementer; an open round goes to a new validator; an open change of the specs already waits for its author or the user. No timer
  decides any of it. `specs_differ` comes first, from M-LIFE-16.
- **Delivery evidence** (`delivered`, what the delivery's card shows of its specs): derived from
  the delivered commit and the saved records, at most one entry per delivery
  (`RecordDeliveredValidation`, system only, replacing that delivery's entry). No guard and no
  transition reads it. Every gated delivery keeps it (a task without stages and without approved specs is not gated, even when it validates itself), whoever presents it: a node's `PresentResult`
  right after it is stored, read from its worktree. A background task of the daemon
  (`crates/daemon-server/src/validation_checks.rs::keep_missing_evidence`) covers the rest: when Alondra
  starts, each task's standing delivery that has none although its task had a round or Alondra
  presented it, read at the commit of the stored reading and compared with that reading's base, from
  the task's worktree or, once removed, from its repository; afterwards, on each committed change,
  only the deliveries Alondra presents itself. Each is tried once while the daemon runs; one that
  cannot be read is logged, changes nothing and is tried again at the next start. A crash between a
  delivery and its evidence is repaired by that start. A node's delivery in flight while the
  daemon's first pass runs records under the same command id, so only one of the two is stored.
- **Persistence and restart**: the whole record is one JSON row of `task_validations`, written by
  the commit that changes it; a task without a row was never validated. A restart keeps every round,
  record and reading, and the guard is a function of them alone: replaying the journal never records
  a new delivery, and a held delivery is read and settled again by the next GitHub round. A
  validator whose host does not come back leaves its round `Interrupted`.

### M-LIFE-18 · One validation of a round (`RoundItem`, added by the validation phase)

```toml state-machine
id = "M-LIFE-18"
code = ["crates/domain-model/src/validation.rs::RoundItem", "crates/domain-rules/src/rules/validation_rules.rs::record_validation", "crates/daemon-server/src/validation_checks.rs::stamp_with"]
truth = ["sqlite:task_validations"]
states = "crates/domain-model/src/validation.rs::ValidationState"
variants = ["Running", "Met", "Unmet", "Incomplete"]
terminals = ["Met", "Unmet"]
initial = ["Running", "Unmet"]
transitions = ["Running -> Met", "Running -> Unmet", "Running -> Incomplete", "Incomplete -> Running", "Incomplete -> Met", "Incomplete -> Unmet", "Met -> Unmet", "Unmet -> Met", "Met -> Incomplete", "Unmet -> Incomplete"]
```

- **Kind**: explicit, product. One thing the spec engine listed as not validated on the round's
  commit: a suite, that a scenario's tests check it (`adequate`), a judgment scenario
  (`judged`) or a reference section, at the fingerprint Alondra read of that commit. Where Probata
  reads the specs: a test a validator rejected (`check`), a judgment (`judged`), the composition of a parent rule
  (`composition`) or a judgment of a person (`person`).
- **Moves**: `RecordValidation` by the round's validator [the round `Validating`; Alondra stamps
  `inputs` from the commit; a judgment has its reasoning, `adequate` met its nearest wrong
  behaviour; incomplete its reason] first makes the round's items what the engine lists on its
  commit (Alondra stamps `listed`; an item at the same fingerprint keeps its state, a new one is
  `Running`), then sets `Met`, `Unmet` or `Incomplete` on the item of that subject, kind and
  fingerprint, and keeps the record. A record read on a commit the round follows (M-LIFE-17) lists
  nothing: the item of its subject and kind takes the fingerprint read there before its state is
  set; a validator that ends before it records leaves its
  `Running` items `Incomplete`, and the next validator of the round owes them again (`Running`).
  `Incomplete` never counts as passed or failed. A `person` item moves only by the user's answer to
  the card the validator asked for (`AskJudgment`, `settle_judgment_card`), while the round lists it
  at the fingerprint the card showed; the task keeps the last 64 cards asked (`TaskValidation::judgment_cards`), and
  an answer to an older card records nothing, so the validator asks again; `RecordValidation` of one is refused `person_judges`.
  The pass of a `check` comes from Probata's ledger, so recording it is refused `pass_from_the_ledger`.
  `Unmet` with its reasoning rejects the test: the round takes the item when it did not list it, born
  `Unmet` and marked `rejected`. While the latest verdict of the task on a test is `Unmet`
  (`TaskValidation::rejected_tests`, at any fingerprint) and the commit still has it, each round lists it
  `Running` and a delivery is refused; only then is `Met`, with its reasoning, accepted. A `check` item not
  marked `rejected`, which only a round of an earlier version holds, is not owed (`RoundItem::owed`).
- **Concurrency**: a validator's `record_validation`, like `ready_for_validation`, is answered
  within the delivery budget (`crates/daemon-server/src/delivery_review.rs::DeliveryReviews::validate`): with its outcome,
  or `validation_pending` while the work goes on without the call. The same call sent again by
  the same sender with the same arguments joins the work under way, whatever its command id
  (`crates/daemon-server/src/domain_api.rs::validation_fingerprint`); a different record runs on its own. Alondra reads the
  round's commit before the command enters the producer workers, so a slow git never holds back
  other nodes' cards, and two calls that need the same commit share one reading
  (`crates/daemon-server/src/validation_checks.rs::CommitReadings`). A record that runs again after its outcome was handed
  over replaces the record of the same subject, kind and fingerprint (`ValidationRecord`s are kept
  once per fingerprint by `TaskValidation::push_record`).
- **Persistence and restart**: inside its round's row of `task_validations`. The readings of the
  last 8 commits a validation needed are an in-memory copy of git's objects, never a source of
  truth: a commit never changes, a reading git could not finish is not kept, and a restart reads
  the commit again. A call running when the daemon stops stored nothing; the node sends it again.

### M-LIFE-19 · Implementer trial (`TrialState`)

```toml state-machine
id = "M-LIFE-19"
code = ["crates/domain-model/src/implementer_trial.rs::TrialState", "crates/domain-rules/src/stage_rules.rs::record_implementer_trial", "crates/domain-rules/src/stage_rules.rs::begin_stage_handover", "crates/daemon-engine/src/accounts.rs::check_current"]
truth = ["file:options.toml", "sqlite:implementer_trial"]
```

- **Kind**: explicit, product. The user configures an implementer trial in `options.toml`
  (`implementer_trial`: how many tasks, and two or more arms of provider, model and effort); the
  domain keeps it with how many tasks it has taken, and hands the arms out in turn to the tasks
  that enter it (`DomainState::trial_arm_due`: in stages, plan approved with light or full specs,
  implementer model not chosen by hand, on the arm's provider).
- **Components**: `trial` × `taken` × `configured`. The options are the truth of the arms and the
  size; the domain is the truth of `taken`. The arm a task took lives in its `TaskStages`
  (M-LIFE-15).
- **Moves**:

| From | Event [guard] | Result |
|---|---|---|
| none | `RecordImplementerTrial` with a trial [system, valid] | `taken = 0`, `configured` |
| any | `RecordImplementerTrial` with the same arms | the new size; `taken` kept; `configured` |
| any | `RecordImplementerTrial` with other arms | a new trial, `taken = 0` |
| any | `RecordImplementerTrial` with none | `configured = false`, `taken` kept: no task enters it |
| `configured`, `taken < tasks` | `BeginStageHandover` with the due arm, for a task without one (M-LIFE-15) | `taken + 1` |
| `taken ≥ tasks` or not `configured` | — | `next_arm` is none: tasks run on their role's selection |

- **Engine**: `check_current` compares the configured trial with the options on every check of
  the options file and records a change; `request_stage` asks for the due arm (M-LIFE-15).
- **Persistence and restart**: one row of `implementer_trial` (JSON), written by the commit that
  changes the domain's trial and read with the domain; the count survives a restart.
- **Review** (`state-machines-review.md`): one truth per fact (options: arms and size; domain:
  `taken`); every move above is one of `configure` and `BeginStageHandover`; a full or removed
  trial only stops handing out arms, every task still runs; a handover's arm is checked against
  the due arm inside the command (`stale_trial`), and a return to the implementer keeps its arm
  without counting again; persisted as above; the count changes only inside the owner's commit;
  no timer decides anything.

### M-LIFE-20 · Task journal residency (`Journals`)

```toml state-machine
id = "M-LIFE-20"
code = ["crates/domain-model/src/journal.rs::Journals", "crates/domain-model/src/lifecycle.rs::release_ended_journals", "crates/domain-model/src/lifecycle.rs::lifecycle_of", "crates/store-sqlite/src/stored_journals.rs::StoredJournals"]
truth = ["sqlite:lifecycle_events", "sqlite:lifecycle_summaries"]
```

- **Kind**: explicit, per task. A task's journal is `Resident` (its records are in memory) or `Released` (only its count is; its records are read from the store when something needs them). **Defined in**: `crates/domain-model/src/journal.rs::read`. A resident journal also notes where the last record of each kind is, so a reader looking back for the last admission, turn end or reopening reads it at once (`Journal::last_of`, `crates/domain-model/src/journal.rs::last_of`); `push`, `extend` and `collect` keep it, and a record that lets go of its text keeps its kind.
- **Source of truth**: `lifecycle_events` in SQLite, always, and for a task that last ended more than `SUMMARY_AFTER_MS` (30 days) ago its row in `lifecycle_summaries`, which stands for every event up to its revision: replay starts from it and the store deletes only the events it covers (`store/src/history_summary.rs`). Memory holds either a copy of the records (`resident`) or their count (`released`, `crates/domain-model/src/journal.rs::extend`); a released journal is restored only if it reads back exactly the count it released (`Journals::restore`, `crates/domain-model/src/journal.rs::records`). A journal is released only when the state has a store to read it back from (`Journals::can_release`, `crates/domain-model/src/journal.rs::remove`).
- **Moves**:

| From | Event [guard] | To / effect |
|---|---|---|
| none | `plan_lifecycle` (a task is created) | Resident |
| Resident | `release_ended_journals` [its lifecycle's phase is Completed or Cancelled, and the state has a source: `read_from` was called] | Released; called after each committed command (`crates/store-sqlite/src/command.rs::stage`), after each owner commit (`crates/store-sqlite/src/owner.rs::journal`) and once on load (`crates/store-sqlite/src/repository.rs::load`). The source is set only on load, for a database that lives in a file (`StoredJournals::of`, `crates/store-sqlite/src/stored_journals.rs::of`, returns none for one in memory); without it `ended_journals_in_memory` (`crates/domain-model/src/lifecycle.rs::ended_journals_in_memory`) finds nothing and `Journals::release` (`crates/domain-model/src/journal.rs::release`) leaves the records where they are |
| Released | `push` / `journal_of` (a command adds a record: `Reopen`, `AdoptOpenPr`) | Resident, after `JournalSource::read` returns exactly the released count; otherwise the command fails with a `lifecycle_journal` error and the journal stays Released |
| Released | `lifecycle_of`, `records`, `contains_key`, `is_released` | unchanged: the kept lifecycle answers while `revision+1` equals the count; no records are read |

- **No state without a way out**: both states leave the other by the rows above; there is no third state, and a journal is never Released without a source (`crates/domain-model/src/journal.rs::contains_key`), so a database in memory keeps every journal Resident and a Reopen needs no read-back; a Released journal whose read-back returns a wrong count is an error that fails the one command and changes nothing (`crates/store-sqlite/src/journal.rs::state`). The source is never removed once set, so the `released and has no store` error (`crates/domain-model/src/journal.rs::read`, `records`) cannot be reached by a journal this code released.
- **Old answers are not applied again**: a read-back journal is not trusted over the count: `restore` refuses a different number of records (`crates/domain-model/src/journal.rs::records`); `Journals::grown` compares counts, so the store writes only the records that are new (`crates/store-sqlite/src/repository.rs::save_changes`).
- **Persistence and restart**: nothing about residency is stored. The store keeps every event; after a restart every ended task is Released again on load (`crates/store-sqlite/src/repository.rs::load`) and a Reopen reads it back.
- **Concurrency**: the store writes with its single writer connection. `StoredJournals::read` opens its own read-only connection (`crates/store-sqlite/src/stored_journals.rs::read`) with a 5-second busy timeout and reads events committed before the journal was released, so it never waits for the writer and sees a consistent snapshot of rows that only a command on that same task could change; and that command holds the domain while it reads. Two commands never apply at once.
- **What reads journals**: `Journals::get`, `get_mut`, `keys()`, `iter()`, iterating the `Journals` itself and `Serialize` see only resident journals, so `get` of a released journal is `None` (`crates/domain-model/src/journal.rs::Journals`); `len`, `contains_key`, `records` and `is_released` count both kinds, and `read` returns the records of either, from the store for a released one. Every production reader is one of:
  - a walker of open tasks, which a done or cancelled task is not: `crates/domain-model/src/lifecycle.rs::turn_await` `end_lapsed_awaits`, `end_lapsed_awaits` `waiting_for_disk`, `crates/domain-model/src/provider_access.rs::claude_held` `claude_held` and `probing` `probing`, which skip a task that is over;
  - a walker of journals that grew: `crates/domain-rules/src/rules/transition.rs::touched_tasks` and `store-sqlite/repository.rs`, both through `grown`;
  - a check that a journal was not lost, which asks `contains_key` and so counts both kinds (`crates/store-sqlite/src/repository.rs::ensure_nothing_removed`);
  - a walker of a state just loaded or built, before `release_ended_journals` runs on it: `crates/domain-model/src/lifecycle.rs::materialize` `read_endings`, `load_journal` `validate_loaded`, `load_journal` `validate_journal`; plus the one that skips a released journal on purpose (`crates/domain-model/src/lifecycle.rs::kept_lifecycles_agree_with_journals`, `kept_lifecycles_agree_with_journals`) and the tests' own (`crates/domain-model/src/lifecycle.rs::lifecycle_of`);
- **What `get(task)` is asked of**: a journal read for one task by `get` finds nothing for an ended task, and every production reader that asks it is right to take that as «no record of that»: it asks about a live execution, a turn, a hold, a pending handoff or a launch, which an ended task has none of. `crates/domain-rules/src/decisions.rs::record_decision_request`, `crates/domain-rules/src/decisions.rs::asked_decision` (`record_decision_request` first requires the task's current SDK execution, which an ended one lacks), `crates/engine-kernel-api/src/untaken.rs::resend_refused`, `crates/engine-kernel-api/src/untaken.rs::wake_command` (only phases InProgress and Delivered), `crates/engine-kernel-api/src/launches.rs::task_record` (`task_record`, for the handover of a staged task and the move of a task to another account, both open), `crates/engine-kernel-api/src/start_failures.rs::ended` (only tasks that are not over), `crates/core/src/allow_always.rs::timeout_words` (an answer to a card of the task, whose cards the end of the task retires), `crates/daemon-engine/src/domain_orchestrator_tools.rs::launch_guarded`, `crates/daemon-engine/src/domain_orchestrator_tools.rs::editable_plan` (`task.started`, a reopening or the over-check decide first), `crates/domain-model/src/situation.rs::delivers_an_answer` (it looks for the inputs a lifecycle still has pending, and an ended one has none), `crates/domain-model/src/provider_access.rs::refused_alone`, `crates/domain-model/src/provider_access.rs::retried_on_outage`, `crates/domain-model/src/lifecycle.rs::over` (guards of the turn of an open task) and the live SDK execution's own reads (`sdk_owner.rs`). Two readers did need an ended task's records and now ask the store through `Journals::read`: `task_failure` (`crates/domain-model/src/crash_report.rs::task_failure`, the crash report the task's detail offers also after it ended) and `folders_of` (`crates/engine-sdk/src/host_folders.rs::folders_of`, the node folders a closing task claims, read after its journal was released); the walker that decides which folders an open task keeps (`DomainClaims::new`) reads resident journals only, because a task that ended owes no receipt. No production code serializes a `DomainState`: it persists in tables, so the released journals are not lost anywhere; JSON round trips exist only in tests, where no store is the source and nothing is released.
- **Time decides nothing**: a journal is released by the phase of its task, never by age.
- **Review** (`state-machines-review.md`): one truth (`lifecycle_events`); two states and the moves above; the way out is the read-back, and a journal is released only where there is a store to read it back from; the count check refuses a stale read; a restart releases again; concurrency as above; no timer.

### M-LIFE-21 · Residency of an ended task's details (`EndedDetails`)

```toml state-machine
id = "M-LIFE-21"
code = ["crates/domain-model/src/details.rs::EndedDetails", "crates/domain-model/src/details.rs::release_ended_details", "crates/domain-model/src/details.rs::restore_details", "crates/store-sqlite/src/stored_details.rs::StoredDetails", "crates/store-sqlite/src/ended_details.rs::restored_for", "crates/store-sqlite/src/ended_details.rs::release_after"]
truth = ["sqlite:interactions", "sqlite:task_stages", "sqlite:task_specs", "sqlite:task_validations"]
```

- **Kind**: explicit, per task, beside M-LIFE-20. The details of a task (its cards, its validation, its specs and its stages) are `Resident` (in `DomainState.interactions` and the task's `validation`, `specs` and `stages`) or `Released` (the task is in `EndedDetails.released`, its cards are gone from `interactions` and the three fields are their defaults; the store keeps them all). **Defined in**: `crates/domain-model/src/details.rs::released`.
- **Source of truth**: the tables `interactions`, `task_stages`, `task_specs` and `task_validations`, always. Memory holds either a copy (Resident) or nothing (Released). A task is released only when the state has a store to read it back from (`EndedDetails::can_release`, `crates/domain-model/src/details.rs::can_release`); the source is set only on load, for a database that lives in a file (`StoredDetails::of`, `crates/store-sqlite/src/stored_details.rs::of`, none for one in memory), so a state built in memory, or in tests without a store, keeps every task Resident.
- **Moves**:

| From | Event [guard] | To / effect |
|---|---|---|
| none | a task is created | Resident |
| Resident | `release_ended_details` [the task is done, or cancelled with nothing left to wind down (`ended_for_good`, `crates/domain-model/src/details.rs::ended_for_good`), and the state has a source] | Released: its cards that no longer wait leave `interactions` and its validation, specs and stages are cleared (`crates/domain-model/src/details.rs::release_ended_details`). A card that still waits for someone, or a decision a plan review of its dependents is about, stays (`kept_after_end`, `crates/domain-model/src/details.rs::kept_after_end`). Called once on load for every task (`crates/store-sqlite/src/repository.rs::load`) and after each committed command for the tasks it read or changed (`release_after`, `crates/store-sqlite/src/ended_details.rs::release_after`, from `crates/store-sqlite/src/command.rs::stage`, after the command was saved at `crates/store-sqlite/src/command.rs::stage`) |
| Released | a command names the task, a card of it, its pull request, its node or a request whose approved plan it holds, or a task related to one of those (`named`, `crates/store-sqlite/src/ended_details.rs::named`; `related_tasks`, `crates/domain-model/src/details.rs::related_tasks`) | Resident for that command: `restored_for` (`crates/store-sqlite/src/ended_details.rs::restored_for`) reads the details back into a copy of the state before the rules see it (`crates/store-sqlite/src/command.rs::stage`); the command's result is saved against that copy, then the tasks it left ended are released again |
| Released | a reader needs them: a screen (`crates/views/src/lib.rs::build`), a validation call (`crates/daemon-server/src/validation_checks.rs::stamp_with`, `delivered_with`), the evidence recovered when Alondra starts (`crates/daemon-server/src/validation_checks.rs::released_without_evidence`), a node starting (`start_reading`, `crates/daemon-engine/src/domain_orchestrator_tools.rs::start_reading`), a provider move (`crates/engine-sdk/src/provider_transition.rs::handoff`), the 30-day summary of its journal (`summarize_journals`, `crates/store-sqlite/src/history_summary.rs::summarize_journals`), which reads its pause cards back before it names the task's last failure: without them a pause by the user would be stored as a session that ended and a lost host would lose its not-resumed, and the summary deletes the events it would be corrected from | unchanged: `with_details_of` / `with_details_for` (`crates/domain-model/src/details.rs::with_details_for`) build a copy with them back and leave the published state as it was |
| Released | `ReopenTask` | Resident: the command names the task, so it reads its details back; once reopened it is no longer ended and `release_after` leaves it Resident |

- **Review** (`state-machines-review.md`), answered for this machine:
  1. **One source of truth**: the four tables above. Memory never writes them back from a Released task: `save_changes` compares the state after the command with the copy that had the details read back (`crates/store-sqlite/src/command.rs::stage`), and the release comes after that save (`crates/store-sqlite/src/command.rs::stage`), so letting go is never seen as a deletion. The load releases only after the whole state was read and validated (`crates/store-sqlite/src/repository.rs::load`).
  2. **Allowed transitions**: only `release_ended_details` (`crates/domain-model/src/details.rs::release_ended_details`) releases and only `restore_details` (`crates/domain-model/src/details.rs::restore_details`) brings back; both are called by the store around a command (`crates/store-sqlite/src/ended_details.rs::restored_for`) and on load. No command sets either state. `validate()` checks the relations of a card that is in memory as before; for a relation whose card left with its released task it checks only that the task is released (`crates/domain-model/src/checks.rs::validate_in`, `validate_in`, `validate_in`, `validate_in`, `validate_in`, `validate_in`, `validate_in`, `validate_in`, `validate_in`, through `card_released`, `crates/domain-model/src/details.rs::card_released`). Those relations were checked while the card was in memory, and nothing changes a released card without reading it back first, so the check skipped is one that already held when the task ended (assumption: the rows on disk are those that were validated; the store writes them only from a validated state).
  3. **No state without a way out**: Released leaves by any command that names the task (reopen, an answer, a merge observed on its pull request) and by every reader above. A card that still waits for the user is never released (`kept_after_end`), so the inbox never loses a card it shows. A read back that fails (database unreadable, a row that does not parse) fails that one command with a `task_details` error and changes nothing (`crates/store-sqlite/src/stored_details.rs::read`, `crates/domain-model/src/details.rs::read`); the task stays Released and the next command or reader tries again.
  4. **Old answers are not applied again**: a released card is changed only by a command that read it back first, so the command sees its stored revision, answer and acceptance, and the usual freshness and `no_effect` refusals apply (an answer to an answered card is refused as it was with the card in memory: test `a_command_that_names_a_card_of_an_ended_task_gets_the_outcome_it_got_with_the_card_in_memory`). A reader's copy is never published.
  5. **What survives a restart**: nothing about residency is stored. Every write is the command's own transaction; on the next start every ended task is Released again on load (`crates/store-sqlite/src/repository.rs::load`) and read back when needed. The evidence a delivery lacks is looked for among released tasks too when Alondra starts (`crates/daemon-server/src/validation_checks.rs::recover_pass`, `released_without_evidence`).
  6. **Concurrency**: the store has one writer and applies one command at a time; `StoredDetails::read` opens its own read-only connection with a 5-second busy timeout (`crates/store-sqlite/src/stored_details.rs::open`) and reads rows committed before the task was released, which only a command on that same task could change, and that command holds the writer. A commit of an SDK owner (`store-sqlite/src/owner.rs`) neither releases nor reads back: it is about a live execution, which an ended task has none of; a task that ends through one stays Resident until the next command that touches it or the next start. The one owner transaction about ended tasks, the 30-day journal summary (`summarize_journals`), reads back without releasing: it takes a copy with the task's cards (`with_details_of`) only to name its failure, and leaves the published state as it was (test `the_summary_of_a_released_task_keeps_the_failure_its_pause_cards_explain`).
  7. **Time decides nothing**: a task is released by its state (ended for good), never by age or a timer.

### M-LIFE-22 · A task's working slot (`Task::slot_since`, `TaskSlot`)

```toml state-machine
id = "M-LIFE-22"
code = ["crates/domain-model/src/slot.rs::TaskSlot", "crates/domain-model/src/slot.rs::settle_slots", "crates/domain-model/src/node_machine.rs::slot_demand"]
truth = ["sqlite:tasks", "sqlite:task_slots"]
```

- **Kind**: explicit, per task. **Defined in**: `crates/domain-model/src/slot.rs`. The gate (M-ENGINE-1), the reason a task
  shows (M-LIFE-6) and the count of working tasks read it; none keeps its own.
- **Components**: `slot_since` (the revision since which the slot is the task's own) × `waits` (a turn that waits for the
  gate's word, and since when) × `host` (the incarnation of the host that runs for the task) × `kept_since` (since when the
  turn of a task the user paused was waiting). Whether the task uses its slot or lends it is derived from its situation
  (`crates/domain-model/src/slot.rs::takes_slot`) and never stored.
- **States**: *without a slot* (`slot_since` none, nothing waits), *in the queue* (`crates/domain-model/src/slot.rs::queued`: a
  turn waits and it owns none) and *owner* (`crates/domain-model/src/slot.rs::owns_slot`).
- **Demand**: every command ends with `settle_slots`, which brings each task to what it asks of the gate now
  (`crates/domain-model/src/node_machine.rs::slot_demand`, derived and never stored).
- **Moves**:

| From | Event [guard] | To |
|---|---|---|
| without a slot | a turn of the task waits for the gate's word | in the queue; `StampQueued` records since when, once |
| in the queue | `GrantSlot` [the gate has a slot and room] | owner |
| without a slot, in the queue | something of the task works: a start, a turn, a command (`crates/domain-model/src/slot.rs::works_now`); of a node that closes, only a command (`crates/domain-model/src/slot.rs::node_closes`) | owner |
| owner | it waits for another task, and nothing of it works | without a slot |
| owner | `ReturnSlots` [more tasks than the limit worked, and it is at a pause] | without a slot, or in the queue if a turn waits |
| in the queue | the user pauses it, or it stops asking | without a slot; a pause keeps since when it waited |
| any | it ends or is archived | without a slot |
| owner | it waits for the user, or nobody can move it | owner: it lends the slot and is neither counted nor in the queue |
| any | its host starts or exits | unchanged but for `host`; the exit of a host it no longer runs changes nothing |

- **Review** (`state-machines-review.md`): one truth, the row of the task and its row of `task_slots`; the moves are made only
  by the domain's rules; the queue is left by the gate's next look, and an owner goes on without it; an exit names its
  host, so a late one of a replaced host changes nothing (`crates/domain-model/src/slot.rs::host_exited`); no timer decides
  anything.
- **Persistence and restart**: written by the commit that changes it. A start of Alondra sends `ReconcileHosts` with the
  hosts whose process lives: in one step the others are recorded gone, and no slot is taken away
  (`crates/domain-model/src/slot.rs::reconcile`). The waits an older `admission.json` kept are read once
  (`ImportQueueTimes`), and the slots it granted give none.

### M-LIFE-23 · Failed hosts of a task in a row (`HostFailures`)

```toml state-machine
id = "M-LIFE-23"
code = ["crates/domain-model/src/host_outcome.rs::HostOutcome", "crates/domain-model/src/host_outcome.rs::HostFailures", "crates/domain-model/src/host_outcome.rs::NextHost", "crates/domain-model/src/host_outcome.rs::next_host", "crates/domain-model/src/host_outcome.rs::record_host_failure"]
truth = ["sqlite:task_host_failures"]
states = "crates/domain-model/src/host_outcome.rs::NextHost"
variants = ["ResumesSession", "StartsAnew", "CannotStart"]
```

- **Kind**: explicit count; what follows it is derived (`crates/domain-model/src/host_outcome.rs::next_host`).
- **Components**: `in_row` × `ends` (the last ends, for the orchestrator's case) × `anew` (a new session took the place of
  one that could not go on) × `missing` (a session found gone: none resumes it again) × `cannot_start` (the case that
  holds the task).
- **Outcomes**: every end of a host has one: `EndedWithoutResult` whatever its exit code, `SessionMissing`,
  `StartFailed`, `StoppedByAlondra`, `AlondraRestarted`. All but the last are failures.
- **Moves**:

| From | Event [guard] | To |
|---|---|---|
| any | a host gives the result of a turn | the count is cleared |
| ResumesSession | a host fails [fewer than `HOST_FAILURES_IN_A_ROW` = 3 in a row] | ResumesSession |
| ResumesSession | the 3rd failure in a row [a turn ran, and the session is not already a new one] | StartsAnew |
| StartsAnew | `RecordFreshSession` | ResumesSession, `anew`, counted from 0 |
| ResumesSession, `anew` or no turn ran | the 3rd failure in a row | CannotStart: the orchestrator's case holds the task (`crates/domain-model/src/host_outcome.rs::enter_cannot_start`) and it lends the slot it owns; the user gets no card |
| StartsAnew | the new session cannot be prepared, up to 6 failures in a row | CannotStart |
| CannotStart | another release starts, its account changes, the user writes to it or the orchestrator settles the case | one more host; another failure goes back to CannotStart (`crates/domain-model/src/host_outcome.rs::try_start_again`) |
| CannotStart | its close reaches it with its worktrees saved and no work owed after the merge: nobody can answer the request to clean up | the task ends and the case with it (`crates/domain-model/src/node_machine.rs::end_unseen_pauses`) |

- **Review** (`state-machines-review.md`): one truth, the row of `task_host_failures`; a failure is counted in the step
  that records the end of its host, once however many takeovers look at it (`counted_before`); CannotStart has the five
  ways out above; no host takes over a task in it (`crates/engine-sdk/src/sdk_owner.rs::takeable`), so a takeover asked for
  before its last failure and run after it does nothing; no timer decides anything.
- **Persistence and restart**: written by the commit that changes it. A restart of Alondra neither adds to the count nor
  clears it.

### M-LIFE-24 · Turns Codex cut by itself (`NativeRetries`)

```toml state-machine
id = "M-LIFE-24"
code = ["crates/domain-model/src/lifecycle/native_cut.rs::NativeRetries", "crates/domain-model/src/lifecycle/native_cut.rs::NativeCut", "crates/domain-model/src/lifecycle/native_cut.rs::record_native_cut", "crates/domain-model/src/lifecycle/native_cut.rs::retry_due_native_turns", "crates/provider-codex/src/normalizer.rs::interrupted_outcome", "crates/provider-codex/src/normalizer.rs::transient_failure", "crates/engine-sdk/src/snooze_clock.rs::retry_due"]
truth = ["sqlite:task_native_retries"]
```

- **Kind**: explicit, per task, beside its lifecycle (M-LIFE-1). `Task::native_retries` holds `cuts` (when each unexplained cut was sent on), `failures` (failures that pass sent on in a row) and `due` (when the turn the last of them ended goes on); `None` when all three are empty.
- **What decides the cause**: the Codex normalizer reads only typed events, never Codex's text. A `turn/completed` with status `interrupted` after a `guardianWarning` of that thread's open turn, or with `codexErrorInfo` `tooManyDenials`, is `TurnOutcome::ReviewerStopped` with the actions that `item/autoApprovalReview/completed` (status `denied` or `aborted`) and `item/completed` (status `declined`) refused in that turn, at most 16, each clipped to 200 characters (`interrupted_outcome`, `reviewed_action`, `declined_item`). Any other `interrupted` is `TurnOutcome::Interrupted`. A `failed` turn whose `codexErrorInfo` is `serverOverloaded`, or `httpConnectionFailed`, `responseStreamConnectionFailed`, `responseStreamDisconnected` or `responseTooManyFailedAttempts` with no HTTP status or one that is not a 4xx other than 408, is `TurnOutcome::Transient` (`transient_failure`); 429 and the other 4xx stay ordinary failures. The store's owner records each of the three, for a Codex execution only, as `RecordNativeCut` instead of `RecordTurnBoundary` (`store-sqlite/src/owner.rs`).
- **Moves** (`record_native_cut`, at the command's `at`):
  - a cut Alondra or the user asked for (`interrupted(journal, turn)`) that is not transient → an ordinary `TurnEnd::Interrupted`, nothing counted;
  - `Reviewer` → the turn ends interrupted and the node is told which actions were refused (`reviewer_stopped`); nothing counted, no card;
  - `Unexplained` with fewer than `CUT_RETRIES` (2) cuts in the last `CUT_WINDOW` (10 min) → the cut is counted and the node is told `CUT_AGAIN` in the same thread; otherwise → `TurnEnd::NativeCutAgain`, the card «Codex cut the turn 3 times»;
  - `Transient` with fewer than `TRANSIENT_RETRIES` (5) failures in a row → `failures + 1`, `due = at + transient_wait(failures)` (2 s doubling up to 30 s); otherwise → `TurnEnd::NativeKeepsFailing`, the card «Codex keeps failing»;
  - `RetryNativeTurns{now}` (`retry_due_native_turns`) → every task whose `due <= now` clears `due` and, when its lifecycle still awaits an instruction, is told `FAILED_AGAIN`;
  - a turn that ends without failure (`record_turn_boundary`) → `failures = 0`, `due = None`.
- **The card**: `SystemCard::TurnEnded`, kind Decide, options `codex_again` («Carry on», which answers as `CARRY_ON` with the counters kept, so it is one more try) and, when the task has no pending selection and a Claude account is signed in, `move_to_claude` («Move to Claude», which the daemon turns into a move of the task to the Claude account the user's distribution picks among those that can take it, `provider_transition::request_move_to_claude`; once the task is on Claude the answer closes the card and the Claude node starts with `MOVED_TO_CLAUDE`, and while it is still on Codex the domain refuses it).
- **What the user sees**: while `due` is set, the lifecycle awaits an instruction and no pause holds the task, it reads `Situation::Waiting(WaitsFor::ProviderApi)` («Codex API · retries by itself»), never paused. A task the user pauses during the wait reads paused; what the end of the wait tells it stays pending until they resume it, and a resume before that end goes back to the wait, so it goes on once.
- **No state without a way out**: `due` always has a time and the snooze clock (`engine-sdk/src/snooze_clock.rs`) wakes at `min(next_snoozed_until, next_native_retry)` and runs `RetryNativeTurns`; a message the user sends during the wait takes the turn's place; `cuts` older than the window stop counting; the cards have the way out of every turn-ended card. Property test: `a_task_never_waits_on_its_provider_without_something_that_ends_the_wait`.
- **Persistence and restart**: the table `task_native_retries` (task id, JSON), written with the task (`store-sqlite/src/provider_accounts.rs`); after a restart the clock reads `due` again and a past one runs at once.
- **Concurrency**: only system commands change it (`RecordNativeCut`, `RetryNativeTurns`), each through the domain's single command path.
- **Time**: `CUT_WINDOW`, `FIRST_WAIT` and `LONGEST_WAIT` decide state, through times the commands carry; the domain reads no clock.

### M-LIFE-25 · Alondra's tools in an Antigravity node (`NodeTools`)

```toml state-machine
id = "M-LIFE-25"
code = ["crates/domain-model/src/node_tools.rs::NodeTools", "crates/domain-model/src/node_tools.rs::ToolsState", "crates/domain-model/src/node_tools.rs::hold_on_blocked_tools", "crates/domain-model/src/node_tools.rs::record_tools_started", "crates/domain-model/src/node_tools.rs::try_tools_again"]
truth = ["sqlite:task_node_tools"]
states = "crates/domain-model/src/node_tools.rs::ToolsState"
variants = ["Awaited", "Started", "StartAgain"]
```

- **Kind**: explicit, per task, beside its lifecycle (M-LIFE-1). `Task::node_tools` holds the execution's `generation` and its state; `None` for a task of another provider and for one whose host an earlier Alondra started, whose turns tell nothing of its tools.
- **Moves**:

| From | Event [guard] | To |
|---|---|---|
| any | a new host starts for an execution on Antigravity (`await_tools`) | Awaited, with its generation |
| Awaited, StartAgain | Alondra's MCP server says it started: `RecordToolsStarted` [same generation] | Started; the account its absence closed takes nodes again, and the card, when it is open, leaves and the task goes on |
| Awaited | a turn ends as usual [no pause already holds the task] (`hold_on_blocked_tools`) | Awaited: the task holds on `SystemCard::ToolsBlocked` and its account becomes `PolicyRefused` (M-PROV-12) |
| Awaited | «Try again» on that card (`try_tools_again`) | StartAgain: the next input goes to a new host in the same session |
| Awaited | the user moves the task to another account, from that card or from the task (`leave_hold_for_the_move`) | Awaited, with the generation of its next host: the card leaves and the task goes on there; the first account still takes no nodes |

- **No state without a way out**: the card offers «Try again» and a move to each account that can take the task, and a notice that comes late takes it away; the account also takes nodes again when it is turned off and on or its access changes. An interrupted or failed turn holds nothing.
- **Persistence and restart**: the table `task_node_tools` (task id, JSON), written with the task (`store-sqlite/src/provider_accounts.rs`), so a host adopted after a restart keeps the notice its agent gave.
- **Concurrency**: only system commands and the answer to the card change it; a notice of another generation is refused.
- **Time**: none; no timer decides anything.

### M-LIFE-26 · A press on a button of a delivery (`ActionRun`)

```toml state-machine
id = "M-LIFE-26"
code = ["crates/domain-model/src/action_runs.rs::ActionRun", "crates/domain-model/src/action_runs.rs::advance_action_runs", "crates/domain-rules/src/rules/action_rules.rs::press", "crates/domain-rules/src/rules/action_rules.rs::report"]
states = "crates/domain-model/src/action_runs.rs::ActionRunState"
variants = ["Requested", "Running", "Done", "Failed", "Withdrawn"]
terminals = ["Done", "Failed", "Withdrawn"]
initial = ["Requested"]
transitions = ["Requested -> Running", "Requested -> Withdrawn", "Running -> Done", "Running -> Failed", "Running -> Withdrawn"]
truth = ["sqlite:task_action_runs"]
```

- **Kind**: explicit, one per press (`Task::action_runs`). **Defined in**: `crates/domain-model/src/action_runs.rs::ActionRunState`.
  The card, the accept warning, the closing of the task and the notice to the phone read it; none keeps its own.
- **States**: `requested` (the press waits for its agent), `running` (the agent took it), and the ends `done`, `failed`
  and `withdrawn`. At most one run of a task is not ended.
- **Moves**:

| From | Event [guard] | To |
|---|---|---|
| none | `PressAction` [the user, the open final delivery, no run open] | `requested`, and the agent is told |
| `requested` | the agent takes the input that carries the press | `running` |
| `running` | `ReportAction` done [its worktree is the delivered commit] | `done` |
| `running` | `ReportAction` failed | `failed` |
| `running` | `ReportAction` needs_change | `withdrawn`, and the delivery is taken back for the change |
| `running` | its turn ends with nothing of its own running [not yet reminded] | `running`, reminded once |
| `running` | its turn ends with nothing of its own running [already reminded] | `failed` |
| `requested`, `running` | the delivery is sent back or replaced, or the task is cancelled | `withdrawn` |

- **Persistence and restart**: written by the commit that changes it. A press is an input of the task's journal, so a
  restart hands a `requested` run once; a `running` one cut with its host is told to check what was done and not to repeat it
  (`crates/domain-model/src/action_runs.rs::cut_message`).
- **Review** (`state-machines-review.md`): one truth, the task's row of `task_action_runs`; every move is a command of the
  domain or `advance_action_runs` at the end of every command; `requested` is moved by the agent and `running` by its report
  or its ended turns, so none waits for nobody; a second press and a report of an ended run are refused; no timer decides
  anything; writes are serialized by the store.

### M-STORE-15 · Saved tool outputs of ended tasks (`task_context_items`)

```toml state-machine
id = "M-STORE-15"
code = ["crates/store-sqlite/src/retention.rs::context_of_tasks_ended_a_week_ago", "crates/store-sqlite/src/owner.rs::reclaim_space"]
truth = ["sqlite:task_context_items", "sqlite:task_history"]
```

- **Kind**: a retention policy of M-STORE-13. The saved tool outputs of a task (`task_context_items`, the context a reopened or continued task starts from) are kept while the task runs and for 7 days after the last revision at which it ended (`crates/store-sqlite/src/retention.rs::context_of_tasks_ended_a_week_ago`); then they are deleted.
- **Source of truth**: the task's last `task_history` revision and its `command_audit.at`; no new column. A task that runs again has a newer last revision that is not an ended state, and it keeps all its outputs; when it ends again the week starts over.
- **Moves**: `kept (task not ended, or ended less than 7 days ago)` → `deleted` by the retention pass, in its own transaction, at most `limit` rows per pass; `delete_context_items` also updates `task_context_usage`. A deleted output is never written back: a reopened task starts without it.
- **No state without a way out**: each pass deletes up to the limit and the next continues from the tasks that still have items; the daemon calls `reclaim_space(4096)` again while it answers that free pages are left (`crates/engine-kernel/src/domain_runtime.rs::retain`; `crates/store-sqlite/src/owner.rs::reclaim_space` returns whether any remain), so the file shrinks to what is kept.
- **Persistence and restart**: the rule reads only stored rows (`task_history`, `command_audit`, `tasks`), so a restart changes nothing; the policy is no domain state and the cache is kept.
- **Concurrency**: each pass is one immediate transaction on the writer connection (`DomainStore::retain`, `crates/store-sqlite/src/retention.rs::retain`), serialized with the commands.
- **Time**: this is a state-deciding use of `WINDOW_MS` (M-STORE-13's window): it deletes a stored copy, never decides what a task is.

## Cards, plans, documents and requests (`CARDS`)

Scope: the interaction machines and the work machines of the domain, outside the turn/node lifecycle. Code: `crates/domain-model/src/` (mainly `rules.rs`, `guards.rs`, `model.rs`, `card_contract.rs`, `rules/plan_review.rs`, `rules/snooze.rs`, `rules/open_pr.rs`, `ownership.rs`, `projection.rs`, `attention.rs`), `crates/engine-orchestrator/src/orchestrator_inbox.rs` (only where it closes requests), `crates/store-sqlite/src/lib.rs` (schema) and `crates/store-sqlite/src/command.rs` (effect outbox). Audited commit: `1567967b9`.

Execution model common to all machines in this area (stated once):

- **Source of truth**: `DomainState` (`crates/domain-model/src/model.rs::DomainState`) persisted in `domain.db` (tables `interactions`, `requests`, `tasks`, `task_waits`, `task_checklists`, `delivery_checklists`, `request_plans`, `plan_reviews`, `request_folds`, `task_creations`, `cleared_requests`, `task_post_merge_work`, …; `crates/store-sqlite/src/lib.rs::TASK_CREATIONS`). The SQL schema only enforces foreign keys, `json_valid` and some ranges; **no card invariant lives in SQL**: all of them are in `DomainState::validate` (`crates/domain-rules/src/rules.rs`), which runs after every command and on load.
- **Transition**: `prepare_transition` (`crates/domain-rules/src/rules/transition.rs::prepare_transition`) clones the state, applies the command (`apply`, `crates/domain-rules/src/rules.rs::apply`) and then runs a fixed chain of sweeps: `tell_changed_dependencies` (`crates/domain-rules/src/rules/transition.rs::tell_changed_dependencies`, tells the node of a started task what `SetDependencies` changed), `take_cancelled_out_of_waits` (`crates/domain-rules/src/rules/transition.rs::take_cancelled_out_of_waits`), `end_lapsed_awaits`, `withdraw_released_stalls`, `hand_back_replaced_deliveries`, `withdraw_deliveries_asked_after` (`withdraw_deliveries_asked_after`), `withdraw_deliveries_behind_their_targets` (`withdraw_deliveries_behind_their_targets`, PRs and documents since #551), `adopt_declared_post_merge`, `finish_settled_deliveries`, `withdraw_cancelled_requests` (`withdraw_cancelled_requests`), `derive_states`, `cancel_orphan_reviewers` (followed by `take_cancelled_out_of_waits` and `derive_states` again when it cancelled a reviewer, `crates/domain-rules/src/rules/transition.rs::prepare_transition`), `retire_cards_of_ended_tasks` (`retire_cards_of_ended_tasks`), `reconcile_snoozed_cards`, `close_finished_messages` (`close_finished_messages`), `close_delivered_plans` (`close_delivered_plans`), effect `RequestTasksOver` (`apply`), `NotifyUser` of `acting` (`apply`), `resume_waiting_nodes` (`crates/domain-rules/src/rules/transition.rs::resume_waiting_nodes`), `wrap_up_step` (`wrap_up_step`), `validate`. Everything is atomic (clone-validate-swap).
- **Checking a command's result**: `prepare_transition` checks the state it leaves with `DomainState::validate_change` (`crates/domain-model/src/checks.rs::validate_change`), which runs the checks of `validate` (`crates/domain-model/src/checks.rs::validate`) only on the entries the command wrote, the keys each `PersistentMap` clone remembers (`crates/domain-model/src/persistent_map.rs::written_since`, `changes_from`), and on the entries whose check reads one of them (`DomainState::recheck`, `crates/domain-model/src/checks/recheck.rs::recheck`). A command that removes an entry, or changes documents, plans, holds or the tasks let go of to disk, is checked whole. Where the invariants are checked after every command, the rules also run the whole check and fail when the two disagree (`crates/domain-rules/src/rules/transition.rs::prepare_transition`).
- **Sweeps after a load**: `retire_cards_of_ended_tasks` and `reconcile_snoozed_cards` read only the tasks and cards a command wrote once a command has swept the state whole since it was read from the store: `DomainState::swept` (`crates/domain-model/src/model.rs::Swept`, `DomainState`), set by `prepare_transition` (`crates/domain-rules/src/rules/transition.rs::prepare_transition`), neither stored nor compared. A state read at a start is not swept, so its first command sweeps whole whatever an older daemon left.
- **Concurrency**: a single writer; the store applies each command inside an `IMMEDIATE` transaction (`crates/store-sqlite/src/owner.rs::begin`) together with its semantic receipt and its outbox (`domain_messages`, `crates/store-sqlite/src/command.rs::stage`).
- **Freshness**: `admit` (`crates/domain-model/src/guards.rs::admit`) rejects `stale_revision` if `expected_revision` is lower than the revision of the *subject* (`subject_revision`, `crates/domain-model/src/checks.rs::subject_revision`): the task for task commands, the interaction for decisions on a card. Every decision on a card raises its `revision`, so two devices deciding on the same card with the same snapshot are serialized: the second gets `stale_revision`.
- **Idempotency**: same `(actor, command_id, epoch)` → the store returns the first result (see M-STORE-2); receipts are deleted by retention. A user/node/orchestrator command that changes nothing is rejected with `no_effect` (`crates/domain-rules/src/rules/effect.rs::no_effect`, `crates/domain-rules/src/rules/effect.rs::pull_requests`); Alondra's (`Actor::System`) may change nothing without error.
- **Restart**: everything in this area is persisted state; nothing lives in memory except the orchestrator's clocks (M-ORCH-6) and `swept`, which a start leaves false so the first command sweeps whole. Effects (`NotifyUser/Agent/Orchestrator`, `RequestTasksOver`, `ReviewDependentPlans`) are written to the outbox in the same transaction and delivered once (M-STORE-1).

### M-CARDS-1 · Life of a card (`Interaction`)

```toml state-machine
id = "M-CARDS-1"
code = ["crates/domain-model/src/model.rs::Interaction", "crates/domain-model/src/checks.rs::open", "crates/domain-model/src/checks.rs::invalidate", "crates/domain-model/src/checks.rs::retire"]
truth = ["sqlite:interactions", "sqlite:interaction_attachments", "sqlite:interaction_holds", "sqlite:interaction_reads", "sqlite:interaction_subjects"]
```

- **Kind**: implicit, composite. State = `withdrawn: bool` × payload (`Information.read_by`, `Question/ActionRequest.answer`, `Delivery{acceptance, is_final, feedback}`) × `task.final_presentation` × `holds` × `snoozed_until` × `clarification`. **Defined in**: `crates/domain-model/src/model.rs::InteractionPayload` (payload), `Interaction` (`Interaction`). Opening: `open()` (`crates/domain-rules/src/ownership_tests.rs::open`).
- **Source of truth**: the table `interactions`. `DomainState.interactions` holds every card except those of ended tasks that no longer wait for anyone: those are read back from the table when something needs them (M-LIFE-21). **Copies and derivatives**: read index (`read_index.rs`, checked equal with `assert_index_matches` by `read_index_tests.rs`), inbox (`crates/domain-model/src/projection.rs::inbox_pending` `inbox_pending`/`card_waits_for_user`), `attention` (`crates/domain-model/src/attention.rs::attention`), apps. **Duplicate that diverges**: `open()` and `card_waits_for_user()` are two definitions of "open"; the inbox also requires an active task, not snoozed, not `out_of_sight`, and for deliveries that `attention` be that card. A system card of an ended task is still `open()` but is not listed (see H-CARDS-2).
- **States**:

| State | Condition |
|---|---|
| Open (question/action) | `!withdrawn && answer == None` |
| Answered | `answer == Some` (final; `ReopenAnswer` only for incomplete groups) |
| Open (notice) | `Information && read_by == ∅ && !withdrawn` |
| Read | `read_by != ∅` |
| Current final delivery | `Delivery{is_final}` and `task.final_presentation == id` and `!acceptance.valid` and `!withdrawn` |
| Accepted delivery | `acceptance.valid` (can be invalidated: goes back to current) |
| Returned delivery | `feedback` with `handed_back`/`HandedBack` in the journal; `final_presentation = None` after `hand_back` |
| Progress (not final) | `Delivery{is_final:false}`: open until accepted or withdrawn |
| Withdrawn/replaced | `withdrawn = true` (`retire`, `crates/domain-rules/src/rules.rs`) |
| Snoozed | `snoozed_until = Some` (only open inbox cards) |
| Clarification requested | `clarification = Some` (blocks the author's next card, R7) |

- **Events, guards, effects**:
  - Create: `PublishInformation` (`crates/domain-rules/src/rules.rs::apply`), `AskQuestion`/`RequestAction` (`apply`), `AskQuestions` (`apply`), `HoldHook`/`HoldQuestions` (`apply`, System only), `RaiseProblem` (`apply`, System or orchestrator), `PresentResult` (`apply`), system cards (`insert_system_card`, `insert_interaction`). All go through `insert_interaction` (`insert_interaction`): new id (`invalid_input` if it exists), `validate_card` (`validate_card`), contract (`NewCard::check`, `crates/domain-model/src/card_contract.rs::check`), author (`card_author`, `crates/domain-model/src/card_contract.rs`), R8 repeated notice (returns the existing one, `crates/domain-model/src/card_contract.rs`), R7 pending clarification (`crates/domain-model/src/card_contract.rs`), R5 one blocking question per node (`crates/domain-model/src/card_contract.rs`), R15 `blocks` (`crates/domain-model/src/card_contract.rs`), `replaces` (R6, `crates/domain-model/src/card_contract.rs`) and slot (R14 `slot_holders`, `crates/domain-model/src/card_contract.rs`) → `retire` of the replaced ones, R17 no cycles (`crates/domain-model/src/card_contract.rs`). Effect: `NotifyUser`/`NotifyOrchestrator`.
  - Answer: `AnswerQuestion` (`crates/domain-model/src/card_contract.rs`): only the recipient; no suggestions or stop cases; already answered → `question_already_answered`; withdrawn → `withdrawn`; active task (or one finishing a cancellation); valid options. Effects: settles Claude/MCP/SDK/lost-host/lifecycle cards, start/post-merge/plan-review problems, `hold_for_plan_review`, and `NotifyAgent` to the current node **only if the group is complete** (`crates/domain-model/src/card_contract.rs`).
  - `ReopenAnswer` (`crates/domain-model/src/card_contract.rs`): only a member of an answered group in an incomplete group.
  - `Withdraw` (`crates/domain-model/src/card_contract.rs`): only the author (or System for holds, system cards and questions to the orchestrator); not answered or accepted; withdraws the whole group and deletes its answers; if it was the current final delivery → `invalidate` + `hand_back`.
  - `MarkRead` (`crates/domain-model/src/card_contract.rs`), `RequestClarification` (`crates/domain-model/src/card_contract.rs`, open, to the user, not hook or System), `SnoozeCard`/`UnsnoozeCard`/`ResurfaceDueCards` (`rules/snooze.rs`), `SettleSuggestion` (`crates/domain-rules/src/rules/snooze.rs`), `SettleStall`, `SettlePlanReview`.
  - Deliveries: `SubmitFeedback` (`crates/domain-rules/src/rules/snooze.rs`), `AcceptDelivery` (`crates/domain-rules/src/rules/snooze.rs`), `DecideProposedPlan` (`crates/domain-rules/src/rules/snooze.rs`), `AuthorizeMerge` (`crates/domain-rules/src/rules/snooze.rs`), see M-CARDS-2.
  - Sweeps: `withdraw_deliveries_asked_after` (new question next to a final delivery → returns the delivery), `withdraw_deliveries_behind_their_pr` (push after delivering → returns it), `retire_cards_of_ended_tasks` (unanswered questions of ended tasks, except System-authored ones; `EndedUnanswered` notice if it ended done), `reconcile_snoozed_cards`.
- **Rejected**: all with a typed `DomainError` (code + field + fix); no panic reachable by input (the `unwrap`s come after prior checks). A command that changes nothing → `no_effect`.
- **Terminals**: answered (except `ReopenAnswer` in groups), withdrawn, read, accepted-and-task-terminal. `acceptance.valid` is **not** terminal: `invalidate` (`crates/domain-rules/src/rules/snooze.rs`) turns it off on any feedback, document revision, push or reassignment.
- **Invariants**: enforced (`validate`): identity/revision, agent card with task, coherent subject, answers within the options, valid acceptance only on the current final delivery (`crates/domain-rules/src/rules.rs`), feedback directed at a target of the delivery. **Enforced since #551**: (a) a non-ended task's `final_presentation` points to a non-withdrawn delivery (`hand_back_replaced_deliveries`, and `presentation()` refuses a withdrawn one) → F-CARDS-5; (b) a question group stays complete or is withdrawn whole (`replaceable` refuses a member) → F-CARDS-2; (c) the targets of the current delivery stay current, documents as PRs (`withdraw_deliveries_behind_their_targets`) → F-CARDS-4. **Assumed, not enforced**: (d) the contract's "Goes away when" (`crates/domain-model/src/card_contract.rs::Retirement`, column of `docs/architecture/cards.md`) is **documentation only**: `Contract.retires` is only read to generate the table (`crates/domain-model/src/card_contract.rs::catalog_table`); no rule applies it.
- **Persistence and restart**: everything persisted. Only tests issue `HoldHook` since the `claude --bg` mod went (M-ENGINE-26), and the Claude hook that waited on one went with it.

### M-CARDS-2 · Final delivery, acceptance and merge (`acceptance_valid` × `MergeAuthorization`)

```toml state-machine
id = "M-CARDS-2"
code = ["crates/domain-model/src/model.rs::Acceptance", "crates/domain-model/src/model.rs::MergeAuthorization", "crates/domain-model/src/model.rs::MergeAttemptState"]
truth = ["sqlite:merge_authorizations", "sqlite:stack_readiness", "sqlite:delivery_feedback", "sqlite:delivery_targets", "sqlite:lifecycle_delivery", "sqlite:pr_decisions"]
```

- **Kind**: explicit, composite. **Defined in**: `Acceptance{valid}` (`crates/domain-model/src/model.rs::Acceptance`), `MergeAuthorization{valid, attempt}` with `MergeAttemptState{Unclaimed, Claimed, Uncertain, Confirmed, Failed}` (`crates/domain-model/src/model.rs::MergeAttemptState`), `Feedback{instruction}`, `stack_readiness`, lifecycle journal (`Presented`/`HandedBack`/`Accepted`).
- **Source of truth**: `interactions.payload`, `merge_authorizations`, `pull_requests.review`, `stack_readiness`.
- **Transitions** (summary):

| From | Event [guard] | To / effect |
|---|---|---|
| no delivery | `PresentResult{is_final}` [node assigned; all open PRs included, except those stacked above the ones named by their commit; no separate questions; checklist covered] | current; `hand_back` of the previous one; `invalidate` |
| current | `AcceptDelivery` [user; same targets; no plan; not blocked; every PR authorizable; no pending message] | accepted + authorizations `accept-<rev>-<pr>` |
| current (with plan) | `DecideProposedPlan{Implement}` [same; not accepted; request `implement-<id>` does not exist] | accepted + `Request implement-<id>` + `request_plans` + `NotifyOrchestrator` |
| current/accepted | `SubmitFeedback` [user; current targets; not (closing ∧ PR merged)] | `invalidate` (or keeps the user's merges if Reply/Question) + feedback + `NotifyAgent` |
| current | `AuthorizeMerge` [PR open at that head; method; no attempt in progress] | valid authorization (invalidates others of the PR) |
| authorization | `ClaimMergeAuthorization` [System; valid; Unclaimed; remote head = approved; base verified; stack ready] | Claimed |
| Claimed | `ObserveMergeAttempt{Uncertain\|Failed}` / `ObservePrState{Merged}` | Uncertain/Failed / Confirmed |
| current | push to the PR (new head) | sweep: `invalidate` + withdrawal + `hand_back` |
| current | PR closed and task discarded | `cancel` (`crates/domain-rules/src/rules.rs::apply`) |
| accepted and settled | node ends / `CompleteTask` | task Done |

- **Rejected**: `acceptance_stale` (targets changed or the delivery is no longer the current one), `stale_head`, `pending_user_reply`, `unanswered_message`, `blocked`, `delivery_uncertain`, `plan_choice_required`, `task_closing`.
- **Invariants**: enforced since #551: an approved plan is read-only. Its effects are irreversible (request created and orchestrator notified), and feedback on it no longer invalidates its acceptance: it becomes a request about the build (`feedback_on_approved_plan`) → F-CARDS-3.

### M-CARDS-3 · Question group (`QuestionGroup`)

```toml state-machine
id = "M-CARDS-3"
code = ["crates/domain-model/src/model.rs::QuestionGroup", "crates/domain-model/src/checks.rs::group_complete", "crates/core/src/model.rs::QuestionStatus"]
truth = ["sqlite:interactions"]
```

- **Kind**: implicit. **Defined in**: `card.group{id,index,total}` on each member; ids `<group>-q<n>` (`crates/domain-model/src/model.rs::QuestionGroup`, `crates/domain-rules/src/rules/card_rules.rs::group_cards`). Complete = all non-withdrawn members answered (`group_complete`, `crates/domain-rules/src/rules.rs`); `group_members` includes the withdrawn ones (`crates/domain-rules/src/rules.rs`).
- **Events**: `AskQuestions`/`HoldQuestions` (create N), `AnswerQuestion` (one), `ReopenAnswer` (undoes one while the group is incomplete), `Withdraw` (withdraws all and deletes answers). `replaces` refuses a member of a group (`question_in_group`, since #551); questions hold no slot, so `slot_holders` never retires one → F-CARDS-2.
- **Effect on completion**: `NotifyAgent` with all the answers; `hold_for_plan_review` (`crates/domain-rules/src/rules/plan_review.rs::hold_for_plan_review`).

### M-CARDS-4 · Snooze (`snoozed_until`, `resurfaced_at_revision`)

```toml state-machine
id = "M-CARDS-4"
code = ["crates/domain-model/src/checks/snooze.rs::snooze_guard", "crates/domain-rules/src/rules/snooze.rs::resurface_card", "crates/domain-rules/src/rules/snooze.rs::reconcile_snoozed_cards"]
truth = ["sqlite:interactions"]
```

- **Kind**: implicit. **Defined in**: `crates/domain-model/src/checks/snooze.rs::snooze_guard`.
- **States and transitions**: visible → snoozed (`SnoozeCard`, guard: open, to the user, in the inbox, task not archived, `until > now`) → visible again by `ResurfaceDueCards{now}` (System), `UnsnoozeCard` (user), new activity of a node on the task, or replacement (`resurfaced_at_revision` on the new card, `crates/domain-model/src/checks.rs::insert_interaction`). Cleared on withdrawal (`retire`) or on close; a task that ends → the snoozed card is withdrawn.
- **Clock**: `now` is supplied by the adapter; nothing in the domain compares against a clock. The adapter is `crates/engine-sdk/src/snooze_clock.rs`: it sends `ResurfaceDueCards{now}` as System when the daemon starts, when the timer of the nearest `snoozed_until` fires, after every commit, and after a change of the system clock or time zone (a time zone change moves no stored instant). A failed return sets no retry timer: the clock waits for the next commit or clock change. The timer only wakes the clock; the stored `snoozed_until` decides which cards return. No findings.

### M-CARDS-5 · Clarification (`clarification`, `answer_clarification`)

```toml state-machine
id = "M-CARDS-5"
code = ["crates/domain-model/src/model.rs::Interaction"]
truth = ["sqlite:interactions"]
```

- **Kind**: implicit. `RequestClarification` (`crates/domain-rules/src/rules.rs::apply`) sets `clarification`; R7 (`clarification_answered`, `clarification_answered`) forces the author's next non-Know card to replace it (`replaces`); the MCP tool `answer_clarification` fills `replaces` and forwards to `ask`, `request_action`, `request_input`, `request_test` or `present_result` (`crates/cli-mcp/src/mcp.rs::answer_clarification`). It is also offered on open final deliveries (`crates/domain-model/src/projection.rs::clarification_action`). A delivery with a clarification holds its merge (`merge_held`, `crates/domain-model/src/projection.rs::merge_held`). Issue #317 proposes withdrawing it whole. It is the main entry to F-CARDS-5.

### M-CARDS-6 · Slots and replacement (`replaces`, `CardSlot`)

```toml state-machine
id = "M-CARDS-6"
code = ["crates/domain-model/src/model.rs::CardSlot"]
truth = ["derived"]
states = "crates/domain-model/src/model.rs::CardSlot"
variants = ["Plan", "FinalResult", "Problem"]
```

- **Kind**: explicit, small. **Defined in**: `CardSlot{Plan, FinalResult, Problem{cause}}` (`crates/domain-model/src/model.rs::CardSlot`). In a task the slot belongs to the task whatever the author; outside, to the author (`crates/domain-model/src/checks.rs::slot_holders`). `replaces` requires same author, not hook, not answered, open (`replaceable`).
- **Copies that diverge**: `replaces` rejects hook cards, `slot_holders` does not (H-CARDS-1); replacing the current delivery through either one now hands it back like `Withdraw` (`invalidate` + `hand_back`, sweep `hand_back_replaced_deliveries`, since #551) → F-CARDS-5.

### M-CARDS-7 · Plan review of dependents (`plan_reviews`)

```toml state-machine
id = "M-CARDS-7"
code = ["crates/domain-model/src/model.rs::PlanReview", "crates/domain-model/src/checks/plan_review.rs::plan_review_pending"]
truth = ["sqlite:plan_reviews"]
```

- **Kind**: explicit. **Defined in**: `PlanReview{task_id, decisions, dependents: BTreeMap<TaskId, Option<PlanReviewSettlement>>}` (`crates/domain-model/src/model.rs::PlanReviewSettlement`), `rules/plan_review.rs`.
- **Events**: opened when the user completes a decision (`Decide`, not permission/plan/elicitation) of a task with unstarted dependents: each dependent gets `HeldForPlanReview` and the orchestrator `ReviewDependentPlans`. Settled per dependent with `SettlePlanReview{Unchanged|PlanChanged|Cancelled}` (orchestrator; System only `Unchanged`, `Answer` deadline of M-ORCH-6) or in bulk with the problem card `keep_plans` (`KeptByUser`).
- **Guards and invariants**: `not_held_for_plan_review` in `AssignTask`; `validate_plan_reviews` (`crates/domain-model/src/checks/plan_review.rs::validate_plan_reviews`): no open dependent with a node. A cancelled dependent stays `None` forever but `plan_review_waiting` filters it. No finding of its own.

### M-CARDS-8 · Checklist of the approved plan (`checklists`, `checklist_marks`, `post_merge_work`)

```toml state-machine
id = "M-CARDS-8"
code = ["crates/domain-model/src/checklist.rs::Checklist", "crates/domain-model/src/checklist.rs::ChecklistMark", "crates/domain-rules/src/rules/task_rules.rs::take_plan_items"]
truth = ["sqlite:task_checklists", "sqlite:delivery_checklists"]
```

- **Kind**: implicit. **Defined in**: `checklists: TaskId → Checklist{plan, items}` (tables `task_checklists`, `delivery_checklists`). Origin: approving a plan held by a hook (`AnswerQuestion` with `approve`, `crates/domain-rules/src/rules.rs::apply`), creating the task of a `request_plans` (`crates/domain-rules/src/rules.rs::apply`), `plan_items` (`take_plan_items`, `take_plan_items`) or `continues` (`apply`). Marks per final delivery (`checklist_marks_cover_the_plan`, `checklist_marks_cover_the_plan`); proof required to complete, confirm cleanup and finish post-merge work (`require_checklist_proof`), and for dependents to see the task landed (`landed`). The points that hold are `checklist_owed`: the unproved ones, except when the final delivery is the one Alondra made for a stopped node (`SystemCard::OpenPrDelivery`, which carries no checklist and never deferred a point), a PR of the task merged, none is open and no work is owed after the merge: the user's merge settles them. `DeclarePostMergeWork` lets a PR be delivered with partial marks (`docs/architecture/cards.md`, "A PR review before publication").
- **Invariants**: enforced (`validate`, `crates/domain-rules/src/rules.rs`): each checklist belongs to a plan of its request; each item has a single task. Assumed: items moved with `plan_items` to a task that is later cancelled only come back through `continues` (no rule returns them). No confirmed finding.

### M-CARDS-9 · Documents and revisions

```toml state-machine
id = "M-CARDS-9"
code = ["crates/domain-model/src/model.rs::Document", "crates/domain-model/src/model.rs::DocumentRevision", "crates/domain-model/src/model.rs::DocumentReview"]
truth = ["sqlite:documents", "sqlite:document_revisions", "sqlite:document_reviews", "sqlite:document_decisions", "sqlite:task_documents"]
```

- **Kind**: implicit. **Defined in**: `Document{current_revision}`, immutable `DocumentRevision{number}`, `DocumentReview{decisions}` per `(task, document)` (`crates/domain-model/src/model.rs::Document`).
- **Events**: `CreateDocument` (node), `ReviseDocument` (node; invalidates **all** tasks that link the document, `crates/domain-rules/src/rules.rs::apply`), `LinkTaskDocument` (manager; shares a document between tasks), `DecideDocumentReview` (user; current revision only). A final delivery with `DocumentRevision` is valid only while that revision is the current one (`targets`, `crates/domain-rules/src/rules.rs`). Since #551 the sweep `withdraw_deliveries_behind_their_targets` returns such a delivery to its node, with a notice naming the document → F-CARDS-4.

### M-CARDS-10 · Requests (`Request`)

```toml state-machine
id = "M-CARDS-10"
code = ["crates/domain-model/src/model.rs::Request", "crates/domain-model/src/request_outcome.rs", "crates/domain-model/src/checks/request_outcomes.rs", "crates/domain-rules/src/rules/request_outcomes.rs", "crates/core/src/tasks.rs::RequestState"]
truth = ["sqlite:requests", "sqlite:cleared_requests", "sqlite:maintenance_requests", "sqlite:message_requests", "sqlite:request_card_replies", "sqlite:request_folds", "sqlite:request_launch", "sqlite:request_origins", "sqlite:request_plans", "sqlite:task_absorptions"]
```

- **Kind**: implicit. **Defined in**: `Request{closed, withdrawn, answer, message, maintenance, cleared, origin, folded_into, reply_to}` (`crates/domain-model/src/model.rs::Request`) + the request's tasks + `request_plans` + cards `system:request_tasks`/`system:request_done`/`<id>-answer`.
- **States**: being defined (open without tasks, `is_defining`), with live tasks, with all tasks ended and open (only the orchestrator moves it), closed with answer (Done/answer card), closed withdrawn (no card), folded into another task, cleared (`cleared`).
- **Transitions**: `CreateRequest`/`CreateCardReply` (user), `TitleRequest`, `CloseRequest` (`crates/domain-rules/src/rules.rs::apply`; `close_request` `close_request`: Done card if it has tasks and the user asked for it, answer card if not), `close_delivered_plans` (automatic close only if all tasks are Done and marked every item of every plan, `close_delivered_plans`), `close_finished_messages` (messages, no card), `withdraw_cancelled_requests` (the user cancelled all unstarted tasks: closed withdrawn, no card), `AdoptOpenPr` (reopens the request, `crates/domain-rules/src/rules.rs::apply`), `ClearCompleted`. Effect `RequestTasksOver` (`prepare_transition`) **only once**, in the commit in which the last task ends.
- **Orchestrator inbox**: `orchestrator_inbox::steps` and `unresolved` chase requests **without tasks** and, since F-CARDS-1 was fixed, requests whose tasks **all ended**: reminder `tasks-ended-unsettled-<request>-<n>` at each rest of the orchestrator until `TASKS_ENDED_REMINDERS` (2) were read by batches that ended with their result, then `Step::Close` by System with the Done card of `tell_it_is_done`.
- **Re-checked after #536** (at `3fc0370ea`):
  - **New transition**: `reopen_requests_with_open_tasks` (`crates/domain-rules/src/rules/transition.rs::reopen_requests_with_open_tasks`) runs in the post-processing of
    **every** command (`prepare_transition`, after `forget_what_ended_tasks_allowed` and before `close_finished_messages`). Any
    request that is `closed` or `cleared` while one of its tasks is not `over()` gets `closed = false`,
    `withdrawn = false`, `answer = None`, `cleared = false`. It is the same reset `AdoptOpenPr` already did
    (`apply`).
  - **Invariant it states**: a request is closed or cleared only while none of its tasks is open, "open" meaning
    `!over()` (`over()` = terminal or `ending.is_some()`, `crates/domain-model/src/lifecycle.rs::ending_of`). A task that is
    `Closing` (lifecycle `Finishing`) is over, so a closed or cleared request may still hold one: that is how
    `CloseRequest` (guard `!t.over()`, `crates/domain-rules/src/rules.rs::apply`) and `RequestTasksOver` (emitted when the last task becomes
    over, `prepare_transition`) already work, and `ClearCompleted` clears such a request on purpose
    (`closed_with_tasks_still_ending`, `crates/domain-model/src/guards.rs::closed_with_tasks_still_ending`).
  - **Who can make it fire**: only `ReopenTask` and `AdoptOpenPr` turn an over task into an open one (no event leaves
    `Finishing` except to a terminal state: entered at `crates/domain/src/lifecycle/commands.rs::finish`, left only at `discharge`). `ReopenTask` requires an
    open request (`crates/domain-model/src/guards.rs::reopen_guard`) and `AdoptOpenPr` resets the request itself, so in a database this release
    wrote the rule changes nothing; it repairs states an earlier release left (a closed or cleared request over an
    open task), on the first command after load.
  - **Persistence**: `closed`, `withdrawn` and `answer` live in the `requests` row and are written by the upsert; at
    `3fc0370ea` the reset of `cleared` was **not** written (the side table only got inserts), so a later full reload
    read the request as cleared and open and refused the whole database → F-STORE-7, fixed since by G3 (#520): the
    save now deletes the `cleared_requests` row.
  - **Done card**: the reset leaves the request's «Done» card where it was; when the request closes again
    `tell_it_is_done` retires every earlier `RequestDone` card of the request before writing the new one, and writes
    nothing when the outcome is the same (`crates/domain-rules/src/rules/request_rules.rs::tell_it_is_done`), so the request keeps a
    single Done card (H-CARDS-5, fixed).
  - Refreshed refs at `3fc0370ea`: `CloseRequest` `crates/domain-rules/src/rules.rs::apply`; `close_request` `close_request`;
    `close_delivered_plans` `close_delivered_plans`; `close_finished_messages` `close_finished_messages`; `RequestTasksOver` `prepare_transition`;
    `withdraw_cancelled_requests` `withdraw_cancelled_requests`; `AdoptOpenPr` `apply`; `ClearCompleted` `apply`; `validate`
    refuses a cleared request that is open at `crates/domain-rules/src/rules.rs`.

- **Task-derived outcomes**: `crates/domain-rules/src/rules/request_outcomes.rs::request_outcome` resolves every own task
  through `outcome_tasks`, following both absorption and every continuation. An active ancestor
  remains pending even when it has successors. Only accepted final deliveries of done tasks and
  merged PR records supply results; the orchestrator's closing headline and answer cannot override
  a task's cancelled or pending state. Requests without tasks retain their free answer.
- **Absorption**: `AbsorbTask` is an orchestrator transition through `Rules::decide`: both tasks
  must be active, the source must have no open PR, and the combined absorption/continuation graph
  must remain acyclic. The same transaction cancels the source and records its destination in
  `DomainState.task_absorptions`. `validate_absorptions` requires existing endpoints and a cancelled
  source; `ReopenTask` refuses an absorbed source. The receiver's completion or cancellation moves
  the original request's outcome next; absorption itself never claims that the work is done.
- **Derived cards and reopening**: after every command, `refresh_absorbed_outcomes` recomputes
  affected outcomes. A pending receiver (including a reopened receiver or any live continuation)
  clears the original request's closed/cleared flags and answer. `tell_it_is_done` retires an older
  different outcome card and creates the canonical replacement, or leaves an identical card alone.
  `validate_new_request_outcomes` refuses a new system card whose title, body, kind or author differs
  from the outcome computed from that committed state. Cancelled, pending and withdrawn outcomes
  suppress unverified legacy summaries; the receiving task is named and linked.
- **Restart and ordering**: `task_absorptions(task_id, into_task)` is an additive SQLite table with
  foreign keys to both tasks, created on open even for existing databases. The repository saves its
  changed edges after task rows and loads them into the domain before validation. Empty older
  databases mean no absorptions; the serialized domain field also defaults to an empty map. Task
  cancellation, edge insertion and derived request/card updates share one store transaction: a
  crash leaves either the earlier state or the complete new state. Command receipts and the
  serialized revision guard handle retries and concurrent clients. No timer decides an absorption
  or completion, and this change adds no external state file or timer.

### M-CARDS-11 · Task creation, dependencies and waits

```toml state-machine
id = "M-CARDS-11"
code = ["crates/domain-model/src/checks.rs::dependency_graph", "crates/domain-model/src/checks.rs::blocks_graph", "crates/domain-rules/src/rules/github_wait_rules.rs::record_wait", "crates/domain-rules/src/rules/github_wait_rules.rs::end_wait", "crates/domain-rules/src/rules/github_wait_rules.rs::drop_waits_nothing_ends"]
truth = ["sqlite:task_dependencies", "sqlite:task_waits", "sqlite:lifecycle_dependencies", "sqlite:task_continuations", "sqlite:task_creations", "sqlite:task_launch_plans", "sqlite:task_relations", "sqlite:task_command_runs", "sqlite:task_github_waits"]
```

- **Commands a node handed over**: `Task.command_runs` (`crates/domain-model/src/command_runs.rs::CommandRun`, table `task_command_runs`) holds each `run_command` call, its commands, their start (with the run of Alondra that started them) and their end. The `command-runs` worker (`crates/command-runs/src/runs.rs::reconcile`) starts what has no start, stops what belongs to a task that ended, and records as cut short what an earlier run of Alondra started; `record_ended` (`crates/domain-rules/src/rules/command_run_rules.rs::record_ended`) tells the node once, when no command of the task still runs, and marks every call told.
- **A delivery GitHub's limit held back**: `Task.github_wait` (`crates/domain-model/src/github_wait.rs::GithubWait`, table `task_github_waits`, so a restart keeps it) holds the delivery and `since`, the revision that recorded it. Both commands are Alondra's alone:

| From | Event [guard] | Result |
|---|---|---|
| no wait | `RecordGithubWait` [the task has not ended and is not closing; `agent_id`, who presented, is its node and its role may present] | waits; `since` is this revision |
| waits | `RecordGithubWait` | waits, with the `since` it had |
| waits | `EndGithubWait` (a good read, M-GH-15) | no wait, and the node is told once to present again, in the same commit; the input's id comes from `since`, so one wait tells once and the next wait tells again |
| no wait | `EndGithubWait` | nothing |
| waits | a final `PresentResult` that goes through | no wait, nothing told |
| waits | the task ends or starts closing (`drop_waits_nothing_ends`, after every command) | no wait, nothing told |
| waits | the task passes to an agent of another role (`stages.handover`, `drop_waits_nothing_ends`) | no wait, nothing told |
| waits | the task has no pull request left, tracked or only noted as opened, so no read could end the wait (`drop_waits_nothing_ends`) | no wait; a node resting on it is woken as for any wait that lapsed (`end_lapsed_awaits`) |

- **Kind**: implicit. **Defined in**: `Task.dependencies` (objective, "landed"), `delivered_dependencies` (reviewer waits for the delivery), `ended_task_waits` (a wait a node declares with `wait_for_tasks` is one of `dependencies`; each ended wait is a `Landed` with the persisted `reason` a cancellation gave and `told`, whether the node was told, `crates/domain-model/src/checks.rs::Landed`, both serde defaults so older rows decode), `stack` (`StackDependency`), `blocks` (reviewer). Acyclic graph (`dependency_graph`, `crates/domain-model/src/checks.rs::dependency_graph`; `blocks_graph` `blocks_graph`). Derived state `WaitingDependency` (`crates/domain-model/src/lifecycle.rs::state_within_phase` `state_within_phase`).
- **Commands**: `CreateTask` (`crates/domain-rules/src/rules.rs::apply`, orchestrator only, with `launch` and `priority`, F-ORCH-8 fixed; refuses a cancelled dependency, F-CARDS-6 fixed), `SetDependencies` (`apply`, refuses a cancelled dependency), `SetRelations` (`apply`, rejects cancelled tasks), `WaitForTasks` (`apply`), `DeclarePostMergeWork{waits_for}` (`wait_targets`, `wait_targets`, rejects cancelled), `SetPriority` (`apply`).
- **Creation preflight**: `crates/daemon-server/src/domain_api.rs::check_launch_plan` requires `launch.mission` to contain at least two non-empty lines before a new task or a suggestion's new task is stored. Missing, blank or one-line missions are refused with `task_mission_required` on `launch.mission`; existing saved launch plans remain usable for validation and reopening. The check reads no file ownership from prose and changes no lifecycle state.
- **Told once**: an accepted delivery waits for its merge in `WaitingDependency` too, so leaving that state does not by itself end a wait for other tasks. `resume_waiting_nodes` (`crates/domain-rules/src/rules/transition.rs::resume_waiting_nodes`) tells the node only when the task waited for others before the command (a dependency still unmet, or no standing delivery: `has_work_before_delivery`, `crates/domain-model/src/lifecycle.rs::has_work_before_delivery`), or when `ended_task_waits` holds an end not told: one that came while the accepted delivery needed nothing of the node, told when that delivery comes back.
- **Dependent of a cancelled task**: only a task that has not started owes a re-plan: `cancelled_dependency` (`crates/domain-model/src/ownership.rs::cancelled_dependency`) → `Owed::Replan` only if the task has not started and has no node (`crates/domain-model/src/ownership.rs::obligation_with`), and the orchestrator's dependency-cancelled notice skips a started task (`dependency_cancelled`, `crates/engine-orchestrator/src/orchestrator_inbox.rs::dependency_cancelled`); it gets a reminder at every rest caused by other work, at most `REPLAN_REMINDERS` (3) (M-ORCH-7, F-ORCH-2 fixed). A started task never keeps a cancelled task as a wait: `take_cancelled_out_of_waits` (`crates/domain-rules/src/rules/transition.rs::take_cancelled_out_of_waits`, run after every command) takes it out of its `dependencies`, and records it in `ended_task_waits` as a `Landed` with `cancelled` and the `reason` of the `CancelTask`/`SettlePlanReview{Cancelled}` that cancelled it. When another task continues the cancelled one (`continues`, past continuations cancelled too), the wait moves onto it: the dependency now names the continuation, the node is told at once that its task now waits for it (the entry is recorded `told`), and the move is undone, leaving the plain end, if it would make a cycle. When the continuation is already over, the wait ends with its result too. Otherwise the end reaches the node with the rest of what it waited for: `resume_waiting_nodes` (`crates/domain-rules/src/rules/transition.rs::resume_waiting_nodes`) tells a task whose dependencies or untold ended waits (`untold_waits`) are over with `dependencies_done_notice`, and marks every `ended_task_waits` entry `told`. A node whose turn ends on a wait nothing holds any more is woken with `EmptyTurn::WaitEnded` (M-LIFE-4). A state stored by an older version with a cancelled task still in a started task's waits is repaired by the next command, since the sweep reads the whole state. When the orchestrator changes a started task's dependencies (`SetDependencies` with its `reason`), `tell_changed_dependencies` (`crates/domain-rules/src/rules/transition.rs::tell_changed_dependencies`) tells the node what was added and removed and why, records the removed ones as told, and `resume_waiting_nodes` skips that task in the same step. A new dependency on a task already cancelled is refused (F-CARDS-6, fixed).
- **Cancellation** (`cancel`, `crates/domain-rules/src/rules.rs`; `close_task`, `crates/domain-model/src/checks/open_pr.rs::close_task`): `invalidate`, withdraws closing/start problems, unanswered questions and cards held by the lifecycle; `Finished{Cancelling}`; `NotifyAgent`. It does not touch dependents itself: the started ones are handled by the `take_cancelled_out_of_waits` sweep of the same transition, the ones not started by the orchestrator (re-plan).

### M-CARDS-12 · Stacks (`stack`, `stack_readiness`)

```toml state-machine
id = "M-CARDS-12"
code = ["crates/domain-model/src/model.rs::StackDependency", "crates/domain-model/src/model.rs::StackReadiness", "crates/domain-model/src/checks.rs::stack_ready"]
truth = ["sqlite:stack_readiness", "sqlite:task_stacks"]
```

- **Kind**: implicit. **Defined in**: `StackDependency{upstream_task, presentation_id, pr_id, head}` + `StackReadiness{ready}` published by the upstream node (`PublishStackReadiness`, `crates/domain-rules/src/rules.rs::apply`); `stack_ready`/`stack_ready_for_merge` block start and merge. A replay of the branch (M-GH-14) moves both `head` fields to the new one (`move_to_head`). `invalidate` turns `ready` off. A cancelled upstream: `cancelled_dependency` treats it as a cancelled dependency. No finding of its own (the identity of moved PRs belongs to the stable pull request identity work).

### M-CARDS-13 · Section of the Tasks list for a request and each task (`Bucket`, derived; added after #536)

```toml state-machine
id = "M-CARDS-13"
code = ["crates/views/src/task_lists.rs::Bucket", "crates/views/src/task_lists.rs::Ended"]
truth = ["derived"]
states = "crates/views/src/task_lists.rs::Bucket"
variants = ["Active", "Finished", "Cleared"]
```

- **Kind**: derived, recomputed on every render; nothing stored. **Defined in** (`crates/views/src/task_lists.rs`):
  `Bucket`, `bucket`, `task_bucket`, `bucket_of`, `request_buckets`, `listed_active`; `Forest::new` and the header text
  `request_state` stay in `crates/views/src/tasks.rs`.
- **Ended groups** (`Ended`, `ended_requests`): the `Finished` bucket is listed in two folded sections. `finished`
  (Delivered) holds a request with at least one ended task in `Done`; `cancelled` (Cancelled) holds every other one,
  those without tasks included. A request still at work is placed by its ended tasks alone. Each group is ordered by
  when it ended (the latest `live.task_since` of those tasks, else `live.request_times`), ties by request id, and
  paged by 20. Both are derived from the task states and the history the daemon already reads: no new fact.
  `sections_of` tells a terminal search result which section lists its task.
- **Request**: `Active` if any of its tasks is not terminal (`Done`/`Cancelled`); else `Cleared` if `cleared` or every
  task is archived; else `Finished` if `closed` or it has tasks; else `Active`. A request that is a message, or
  answered without tasks, has no bucket until it has tasks. A task whose request does not exist gets one anyway:
  `Active` if any of its tasks is open, else `Finished` (`request_buckets`).
- **Task**: `Active` whenever it is not terminal, whatever its request says or whether it has one; otherwise `Cleared`
  if archived or its request is `Cleared`, else `Finished`.
- **Invariant** (`task-states.md`, "Every task that has not ended is in exactly one block of the Tasks list"; test
  `every_open_task_is_in_exactly_one_block_whatever_its_request_says`, `crates/views/src/tests.rs::every_open_task_is_in_exactly_one_block_whatever_its_request_says`): an open task is
  never folded or hidden. Before #536 a closed, cleared or missing request put it in Completed or nowhere.
- **Two notions of "open"**: the list uses `!state.terminal()`, the domain (`CloseRequest`, `ClearCompleted`,
  `reopen_requests_with_open_tasks`) uses `!over()`. They differ only for a `Closing` task: closed or cleared
  requests may hold one, and the list now shows that request and task as active until the task ends. Visible effect:
  F-CARDS-7.

### Findings

#### F-CARDS-1 · A request whose tasks ended depends on a single message to the orchestrator: if that batch does not close it, it stays open forever with no result card (issue #353)
**Status: FIXED** in #553, as the user decided on 2026-11-22. `orchestrator_inbox::steps` treats an open request
(not a message) whose tasks all ended like a request without tasks: `tasks_ended` sends the reminder
`tasks-ended-unsettled-<request>-<n>` (new `InboxCard::TasksEndedNotice`, a reserved prefix) when the orchestrator rests
with nothing waiting for it; once `TASKS_ENDED_REMINDERS` (2) reminders were read by batches that ended with their result,
`Step::Close` closes it as System and `close_request` raises the Done card summing up each task. `unresolved` lists such a
request until a reminder is on its way. Test:
`orchestrator_inbox::tests::a_request_whose_tasks_ended_is_reminded_twice_then_closed_by_alondra_with_its_done_card`
(without the fix: no reminder, and `unresolved` is empty).
**Class**: CONFIRMED (that nothing claims it again). Whether the batch fails to close it depends on the model or on a cut, which is probabilistic. · **Severity**: S2 · **Probability**: medium (one omission by the model is enough; issue #353 observed it) · **Overlap**: issue #353 (NEW evidence: exact paths showing why there is no second chance). Related to F-ORCH-1 and F-STORE-3 (ways of losing the single message). `git log` of `orchestrator_inbox.rs`: no later fix.
**Status**: still holds at `3fc0370ea`. #536 adds `reopen_requests_with_open_tasks` in the same post-processing (`crates/domain-rules/src/rules/transition.rs::prepare_transition`), but it only reopens requests that hold an open task; the request of this finding has every task over, so nothing changes for it. Refreshed refs at `3fc0370ea`: `RequestTasksOver` `crates/domain-rules/src/rules/transition.rs::prepare_transition`, `close_delivered_plans` `close_delivered_plans`, `close_finished_messages` `close_finished_messages`.
Still holds at `68770a298`: #516 rewrote the orchestrator inbox, but `steps` and `unresolved` still skip every request that has a task (`crates/engine-orchestrator/src/orchestrator_inbox.rs::steps`, `unresolved`), so a request whose tasks all ended is still neither reminded nor raised. #516 only makes the orchestrator's close of it carry the outcome `tasks_ended` (`check_close_outcome`, `crates/domain-rules/src/rules/transition.rs::close_finished_messages`).
- **Invalid state/transition and broken invariant**: a user request open, with all its tasks ended, no Done/answer card and no owner. Breaks "Inbox is the channel" (every request ends with a result card) and the rule that every state has an owner.
- **Evidence**:
  1. `RequestTasksOver` is only emitted in the commit in which the request **becomes** one with all tasks ended: `crates/domain-rules/src/rules/transition.rs::prepare_transition` filters with `!ended_before.contains(id)`. The test `crates/domain-rules/src/request_over_tests.rs::the_last_task_done_hands_its_open_request_to_the_orchestrator_once` (`…hands_its_open_request_to_the_orchestrator_once`) fixes that "once".
  2. The effect becomes a single outbox message to the orchestrator (`crates/store-sqlite/src/command.rs::stage`).
  3. Automatic close only in two cases: `close_delivered_plans` (`crates/domain-rules/src/rules/transition.rs::close_delivered_plans`: all tasks Done and every item of every plan marked) and `close_finished_messages` (`close_finished_messages`, only `message`, no card). A normal request, or one with a cancelled task, or without a plan, does not qualify.
  4. The orchestrator inbox only chases requests **without tasks**: `crates/engine-orchestrator/src/orchestrator_inbox.rs::steps` (`if tasks.any(...) { continue }`) in `steps`, and `unresolved` in `unresolved` (what a batch leaves without a result). A request with ended tasks appears in neither, so there is no reminder and no problem card.
  5. There is no deadline or domain obligation for it: `obligation()` is per task, and its tasks are ended.
- **Minimal sequence**: 1) user request R with a task T; 2) T ends (Done, or cancelled after starting); 3) the batch that receives the message ends without `close_request` (the model omits it, its `close_request` is refused, or a restart cuts the batch: F-ORCH-1, or the uncertain message is discarded at 24 h: F-STORE-3); 4) nothing mentions it again.
- **Impact**: the user never sees how their request ended; the request counts as open in the views.
- **Deterministic test and ablation**: orchestrator, pure domain with `wiring::open`, like the `orchestrator_inbox.rs` tests: create R and T, end T, mark the orchestrator's message as delivered without closing R, call `steps(&state)` and `unresolved(...)`: today neither mentions R. Assert there is a step (reminder or close) for R. Ablation: remove the fix and see `steps` empty.
- **Expected fix and files**: treat "open request with all its tasks ended" as an orchestrator-inbox case like requests without tasks (reminder at every rest with a cap, then close by Alondra with the Done card of `tell_it_is_done`, which already knows how to summarize cancelled tasks and merged PRs). Files: `engine-orchestrator/src/orchestrator_inbox.rs` (`steps`, `unresolved`), maybe `rules.rs` (close by System).

#### F-CARDS-2 · Replacing one question of a group leaves the group incomplete forever: the node never receives the other answers
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low (the node must replace one specific member) · **Overlap**: none in the plans of related work or in open issues. #317 (remove clarifications) does not cover it.
**Status**: FIXED in #551 (commit `60d638a0e`): `replaceable` refuses a member of a group with `question_in_group` (field `card.replaces`); the node withdraws the group and asks it again whole. Test: `card_protocol_tests::replacing_one_question_of_a_group_is_refused_and_the_group_is_replaced_whole`, failing on `10ebafced` and passing with the fix.
- **Invalid state/transition and broken invariant**: a group with one withdrawn member and the rest answered; `group_complete` is false forever, so the joint answer the contract promises ("the node gets every answer at once when the last one is answered", `crates/domain-model/src/model.rs::CardSpec`) never arrives. `Withdraw` does handle the whole group (`crates/domain-rules/src/rules.rs::apply`); `replaces` does not.
- **Evidence**:
  1. `replaceable` (`crates/domain-model/src/checks.rs::replaceable`) only looks at author, hook, answered and open: it accepts a group member.
  2. `insert_interaction` withdraws only that card (`crates/domain-model/src/checks.rs::insert_interaction`), not its siblings, and does not delete their answers.
  3. R5 does not prevent it if the new card is not blocking or not "one at a time": `one_blocking_ask` exits at `one_blocking_ask` (`!blocking || !kind.one_at_a_time()`); `request_test` is `Test` and its `blocking` defaults to `false` (`crates/cli-mcp/src/mcp.rs::attach_card`); `ask` allows `blocking: false`.
  4. `group_members` includes the withdrawn one (`crates/domain-rules/src/rules.rs`) and `group_complete` requires all `!withdrawn && answered` (`crates/domain-rules/src/rules.rs`): false forever.
  5. `AnswerQuestion` only notifies the node if the group is complete (`apply`); `hold_for_plan_review` does not act either (`crates/domain-rules/src/rules/plan_review.rs::hold_for_plan_review`).
- **Minimal sequence**: 1) the node asks a group `g` (q1, q2, q3); 2) the node rephrases q1 with `ask{blocking:false, replaces:"g-q1"}` (or `request_test` with `replaces`); 3) the user answers q2, q3 and the new one; 4) the node receives only the answer of the new card; the answers of q2 and q3 never arrive (and a decision that was meant to hold dependents' plans does not hold them).
- **Impact**: user answers lost; the node stays without them or stops, and the stop is resolved with a default instruction.
- **Deterministic test and ablation**: pure domain, `card_tests.rs`, with `asks(three())`, `ask(...)`, `answer_card`, `told_the_node`: `asks(three())`; `ask("again","t",false, decide(..) with replaces=Some("g-q1"))`; answer `g-q2`, `g-q3`, `again`; assert the node receives the answers of q2 and q3 (or that the replacement is rejected). Today `told_the_node` counts 1 (only `again`) and no notice carries q2/q3. Ablation: with the fix in `replaceable`, revert it and see the test fail.
- **Expected fix and files**: either `replaceable` rejects a group member (`card.replaces` must name the whole group and replace it with another group), or replacing a member withdraws the group like `Withdraw`. Files: `rules.rs` (`replaceable`, `insert_interaction`).

#### F-CARDS-3 · Requesting changes (or just replying) on an already approved plan while its task closes disapproves it but leaves the implementation request alive: the plan is implemented twice or with the old version
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low-medium (window = how long the node takes to clean up; the action stays enabled on the card) · **Overlap**: none known. #326 ("explain it simply" in plan review) touches the same card but not this rule.
**Status**: FIXED in #551 (commit `60d638a0e`): feedback on an approved plan keeps it approved and its node cleaning up; it becomes a request with `reply_to` naming the plan and its build: a new request for changes, a message to the orchestrator for a reply or a question. Test: `card_protocol_tests::requesting_changes_on_an_approved_plan_becomes_a_new_request`, `replying_on_an_approved_plan_reaches_the_orchestrator_as_a_note_on_the_build`, failing on `10ebafced` and passing with the fix.
- **Invalid state/transition and broken invariant**: `request_plans[implement-<p>]` exists and the orchestrator is already building that plan, while delivery `p` is back to unaccepted and its node rewrites the plan. A second approval creates another independent implementation request.
- **Evidence**:
  1. `DecideProposedPlan` accepts the delivery and in the same commit creates `Request implement-<p>`, `request_plans` and `NotifyOrchestrator` (`crates/domain-rules/src/rules.rs::apply`).
  2. With a live node the task does not end: `finish_settled_deliveries` requires `!wraps_up(t)` (`crates/domain-model/src/lifecycle.rs::finish_settled_deliveries`); `wrap_up_step` asks for cleanup (`crates/domain-rules/src/rules/close_rules.rs::wrap_up_step`). The task stays non-terminal.
  3. The inbox offers `submit_feedback` on every delivery, judged by its guard (`crates/domain-model/src/projection.rs::item_given`).
  4. `feedback_guard` (`crates/domain-model/src/guards.rs::feedback_guard`) only rejects during closing if the delivery has a **merged** PR (`in_cleanup && merged_delivery`); a plan is a text delivery: `merged_delivery` is false (`crates/domain-model/src/checks.rs::merged_delivery`). `presentation()` passes (task not terminal, still the current one, text targets).
  5. `SubmitFeedback` invalidates the acceptance: `Changes` with `invalidate_feedback` → `invalidate` (`crates/domain-rules/src/rules.rs::apply`, `crates/domain-rules/src/rules.rs`); `Reply`/`Question` with `invalidate_keeping_user_merges`, which only restores acceptances of deliveries with a user merge authorization (`invalidate_keeping_user_merges`): a plan has none, so it is also disapproved. `wrap_up_step` clears `asked_at` (`wrap_up_step`), the node leaves cleanup and receives "The user requested changes…".
  6. Nothing touches `request_plans` or the created request. The node presents a new plan `p2`; `decide_plan_guard` only checks that `implement-<p2>` does not exist (`crates/domain-model/src/guards.rs::decide_plan_guard`) → second request; `CreateTask` on it passes `approved_plan_has_task` because it compares by `presentation_id` (`crates/domain-rules/src/rules.rs::apply`).
- **Minimal sequence**: 1) a node with plan `p` delivered; 2) the user approves (`DecideProposedPlan`); 3) before the node finishes cleanup, the user presses "request changes" or replies on the same card (another device with the view refreshed, or the same one); 4) the orchestrator has already created tasks for `implement-p`; 5) the node delivers `p2`; 6) the user approves `p2` → two implementation requests.
- **Impact**: duplicated work or work built on a plan the user wanted to change; the changes do not reach the orchestrator.
- **Deterministic test and ablation**: pure domain, `proposed_plan_tests.rs` (`delivered_with_plan()` already has a live node): `decide(Implement)`; then `SubmitFeedback{Changes}` on `report` with `targets: text()`. Today it passes and `accepted(&s,"report")` is false with `s.request_plans["implement-report"]` present. Assert the chosen behavior (rejection `plan_approved`, or the request withdrawn/the orchestrator notified). Ablation: revert the new guard and see the test let the feedback through.
- **Expected fix and files**: a product decision. Suggested direction: an approved plan admits no change-feedback; its card only offers replying without disapproving (or the feedback opens a new linked request). Files: `guards.rs` (`feedback_guard`), `rules/delivery_rules.rs` (`invalidate_keeping_user_merges` for plans), `projection.rs` (offered action).

#### F-CARDS-4 · A new revision of a document leaves dead the final delivery that carries the previous one: neither accepting nor requesting changes works and nobody returns it
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low (documents shared or revised after delivering) · **Overlap**: none known.
**Status**: FIXED in #551 (commit `60d638a0e`): the sweep `withdraw_deliveries_behind_their_targets` (the PR sweep extended to documents) withdraws the delivery, hands it back and tells its node which document changed. Test: `card_protocol_tests::a_new_revision_of_a_shared_document_hands_back_the_other_tasks_delivery_and_tells_its_node`, `a_node_that_revises_its_delivered_document_gets_its_delivery_back`, failing on `10ebafced` and passing with the fix.
- **Invalid state/transition and broken invariant**: a `ForYourReview` task with a current delivery whose buttons all fail with `acceptance_stale`; the node is not notified (if the document was revised by another task). Breaks rule 7 in reverse (a card that waits for the user and that the user cannot resolve) and "a state with an owner".
- **Evidence**:
  1. `ReviseDocument` changes `current_revision` and `invalidate`s **all** tasks that link the document (`crates/domain-rules/src/rules.rs::apply`), without a `NotifyAgent` effect and without returning any delivery.
  2. `presentation()` calls `targets()` (`crates/domain-rules/src/rules.rs`), which rejects a `DocumentRevision` that is no longer the current one (`crates/domain-rules/src/rules.rs`, `acceptance_stale`). Used by `accept_delivery_guard` (`crates/domain-model/src/guards.rs::accept_delivery_guard`), `decide_plan_guard`, `feedback_guard` (`crates/domain-model/src/guards.rs::feedback_guard`) and `CompleteTask`.
  3. For PRs the equivalent sweep exists (`withdraw_deliveries_behind_their_pr`, `crates/domain-rules/src/tests.rs::hand_back`: new head → withdraw + `hand_back` + notice to the node); for documents there is none.
  4. The inbox still lists the delivery: `card_waits_for_user` does not look at whether the targets are current (`crates/domain-model/src/projection.rs::card_waits_for_user`), and `attention` stays `Act` because `open(p)` does not look at them (`crates/domain-rules/src/ownership_tests.rs::open`).
  5. Sharing a document between tasks is allowed to the manager (`LinkTaskDocument`, `crates/domain-rules/src/rules.rs::apply`; MCP tool `link_task_document`, `crates/cli-mcp/src/mcp.rs::orchestrator_domain_tools`).
  6. The test `crates/domain-rules/src/tests.rs::document_revision_invalidates_entire_joint_delivery` only checks that `AcceptDelivery` fails and the task does not end up Done; it does not look at the inbox or at the delivery's fate.
- **Minimal sequence**: 1) tasks A and B link document D (v1); 2) B delivers final with `DocumentRevision{D, v1}`; 3) A's node runs `revise_document(D)` → v2; 4) the user opens B's card: "Accept" and "Request changes" return `acceptance_stale`; B's node knows nothing. Single-task variant: B's node revises D after delivering and ends its turn without presenting again.
- **Impact**: a task stuck in "for review" with a card that has no way out; only cancellation or a message to the node by another route gets it out.
- **Deterministic test and ablation**: pure domain, extending `crates/domain-rules/src/tests.rs::document_revision_invalidates_entire_joint_delivery`: after `ReviseDocument`, assert the task is back in progress (`final_presentation == None`, `HandedBack` in its journal) and there is a `NotifyAgent` to B's node; with two tasks, that B's node receives the notice. Today `final_presentation` still points to the delivery and `SubmitFeedback` also fails with `acceptance_stale`. Ablation: remove the new sweep and see the test fail.
- **Expected fix and files**: a sweep `withdraw_deliveries_behind_their_document` symmetric to the PR one (withdraw, `invalidate`, `hand_back` with a notice "the document changed: present the current revision") for each affected task. Files: `rules/transition.rs` (`prepare_transition`, new sweep next to `prepare_transition`).

#### F-CARDS-5 · Replacing the current final delivery with a card that is not another final delivery withdraws it without returning it: the task stays "Delivered" with no card for the user
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low-medium (answering a clarification with a note is natural; #317 would remove the main entry but not the orchestrator one) · **Overlap**: #317 (remove clarifications) removes entry 5 but not 4/5-orchestrator; NEW evidence. #376 ("Action cards require an explicit response to the correct card") is a different matter.
**Status**: FIXED in #551 (commit `60d638a0e`): the sweep `hand_back_replaced_deliveries` gives a replaced current delivery the effects of `Withdraw`, and `presentation()` refuses a withdrawn delivery. Test: `card_protocol_tests::a_progress_note_that_replaces_the_final_delivery_hands_it_back`, `a_question_to_the_orchestrator_that_replaces_the_final_delivery_hands_it_back`, `a_withdrawn_delivery_cannot_be_accepted`, failing on `10ebafced` and passing with the fix.
- **Invalid state/transition and broken invariant**: `task.final_presentation` points to a `withdrawn` delivery; the journal is still `Presented` (phase Delivered, obligation `User`); the inbox lists nothing of the task. Breaks rule 7 ("A task waits for the user only on a card the inbox lists") and the assumed invariant "the current delivery is not withdrawn" (`validate`, `crates/domain-rules/src/rules.rs`, does not check it).
- **Evidence**:
  1. `Withdraw` of the current delivery does `invalidate` + `hand_back` (`crates/domain-rules/src/rules.rs::apply`). `replaces` does not: `insert_interaction` only calls `retire` (`insert_interaction`, `retire` at `crates/domain-rules/src/rules.rs`).
  2. `replaceable` accepts as the old one any open card of the same author, including its final delivery (`replaceable`).
  3. The sweeps do not fix it: `withdraw_deliveries_asked_after` only reacts to a question **to the user** (`asked_aside` → `unanswered_card` requires `recipient == User` and a question payload, `unanswered_card`); `withdraw_deliveries_behind_their_pr` skips withdrawn deliveries (`withdraw_deliveries_asked_after`).
  4. `PresentResult{is_final:false}` with `card.replaces` reaches `insert_interaction` (`apply`) and does not `hand_back` because it is not final (`apply`); it is only rejected if there is an open PR (`pr_needs_final`, `apply`).
  5. The natural entry is clarification: the user asks to clarify a final delivery (offered on open deliveries, `crates/domain-model/src/projection.rs::clarification_action`); R7 forces the node's next non-Know card to replace it (`crates/domain-model/src/checks.rs::clarification_answered`); `answer_clarification` accepts `present_result` as the replacement and sets `replaces` (`crates/cli-mcp/src/mcp.rs::answer_clarification`). Another: `ask`/`request_action` addressed to the orchestrator with `replaces` = the delivery.
  6. Result: `state_within_phase` → `ForYourReview` (`crates/domain-model/src/lifecycle.rs::state_within_phase`, `attention` = `Idle` because `!open(p)`, `crates/domain-model/src/attention.rs::attention_given`); `card_waits_for_user` lists neither the delivery (attention is not `Act`) nor the progress (not the current one) (`crates/domain-model/src/projection.rs::card_waits_for_user`).
  7. Side effect: `presentation()` does not look at `withdrawn` (`crates/domain-rules/src/rules.rs`), so a client with the old button can accept the withdrawn delivery and the task closes with it.
- **Minimal sequence**: 1) the node delivers a final text delivery `d1`; 2) the user presses "Ask for clarification" on `d1`; 3) the node answers with `answer_clarification{replacement:{tool:"present_result", arguments:{is_final:false,…}}}` (a progress note that clarifies); 4) `d1` is withdrawn, the task stays "Delivered", the inbox shows nothing and the node ends its turn.
- **Impact**: a task stopped at "For you" with no card; it only leaves if the node presents again or the user cancels/writes by another route.
- **Deterministic test and ablation**: pure domain, `card_tests.rs`: deliver final text `d1`; user `RequestClarification`; node `PresentResult{is_final:false, card.replaces: Some("d1")}`. Assert the task no longer reads `ForYourReview` with `final_presentation == Some(d1)` (there must be `HandedBack` or the command must be rejected) and that `situation` is not "Delivered" without a card in `inbox_items(&s)`. Today it fails. Variant with `AskQuestion` to the orchestrator. Ablation: revert the fix.
- **Expected fix and files**: replacing the current delivery with any card goes through the same path as `Withdraw` (`invalidate` + `hand_back`), or `replaceable` only allows replacing a final delivery with another final delivery. In addition `presentation()` must reject a withdrawn delivery. Files: `rules.rs` (`insert_interaction`, `replaceable`, `presentation`).

#### F-CARDS-6 · `CreateTask` and `SetDependencies` accept an already cancelled dependency: the task is born waiting for something that will not come (issue #323)
**Status: FIXED** in #553 (the guard; the re-pointing replacement command of #323 is not part of it). Both
commands call `no_cancelled_dependency` before changing anything and refuse with `invalid_input`, field `dependencies`,
like `SetRelations`. Test: `attention_tests::a_task_cannot_be_made_to_wait_for_a_cancelled_one` (without the fix both
commands are accepted).
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: medium (#350 describes it) · **Overlap**: #323 and #350 (NEW evidence: the unguarded entry and the asymmetry with `SetRelations`/`wait_targets`); F-ORCH-2 (the loop it feeds). The note in `task-states.md` ("Waiting for a cancelled task advances only when the orchestrator is idle…") describes the same gap.
- **Invalid state/transition and broken invariant**: a new task in `WaitingDependency` on a cancelled task; it only leaves if the orchestrator re-plans it, and that reminder is the loop of F-ORCH-2.
- **Evidence**:
  1. `CreateTask` copies `dependencies` without looking at their state; `dependency_graph` only checks existence and cycles (`crates/domain-rules/src/rules.rs::apply`, `dependency_graph`). `SetDependencies` likewise (`apply`).
  2. By contrast `SetRelations` rejects cancelled tasks (`apply`) and so does `wait_targets` (`wait_targets`): the rule exists but not in the two most used commands.
  3. `landed` is never true for a cancelled one (`landed`) → `waits_are_over` fails → `WaitingDependency` (`crates/domain-model/src/lifecycle.rs::admit_execution`); `cancelled_dependency` → `Owed::Replan` only if the task has no node and has not started (`crates/domain-model/src/ownership.rs::cancelled_dependency`, `crates/domain-model/src/ownership.rs::obligation_with`). With an assigned node (`CreateTask{agent_id}`), the situation says "waiting for another task" and the node never gets a notice (`resume_waiting_nodes` only notifies when the wait ends, `crates/domain-rules/src/rules/transition.rs::resume_waiting_nodes`). Since then a started task no longer stays in this state: `take_cancelled_out_of_waits` takes the cancelled task out of its waits and its node is told (M-CARDS-11); a task not started still goes to the orchestrator.
  4. It is exactly the sequence of "moving" a task with `create_task` + `cancel_task` (#350) when the orchestrator creates the replacement pointing at the old one or does not re-point the dependents: there is no replacement command that re-points.
- **Minimal sequence**: 1) A cancelled; 2) the orchestrator creates B with `dependencies: {A}`; 3) B waits; 4) every orchestrator rest generates a reminder (F-ORCH-2) until it calls `set_dependencies`/`cancel_task`.
- **Impact**: a task that does not start and orchestrator batches wasted.
- **Deterministic test and ablation**: pure domain, `tests.rs`: cancel A; `CreateTask{dependencies:{A}}` and `SetDependencies{A}` must be rejected (`invalid_input`, field `dependencies`) like `SetRelations`. Today they pass. Ablation: remove the guard.
- **Expected fix and files**: the same guard as `SetRelations` in `CreateTask` and `SetDependencies`; and for #323, a replacement command that re-points the dependents of the cancelled task to its replacement in the same commit. Files: `rules.rs`.

#### F-CARDS-7 · Clear completed takes a closed request whose last task is still ending, which the Tasks list now shows as active (#536)
**Class**: CONFIRMED (at `3fc0370ea`) · **Severity**: S3 (nothing is lost; a request and its task vanish from the list without ever being shown as completed) · **Probability**: medium (the orchestrator closes a request as soon as its last task starts ending, and the node's cleanup takes minutes; any «Clear completed» in that window, offered whenever the Completed section has anything else) · **Overlap**: none in the referred tasks or the open issues. Introduced by #536, which moved such a request from Completed to the active list without changing what the clear takes.
- **Invalid state/transition and broken invariant**: a request with `cleared = true` listed in the active part of the Tasks list, and a «Clear completed» that takes something the Completed section does not show. `clear_guard` says it takes "what the user saw" as completed (`crates/domain-model/src/guards.rs::clear_guard`); since #536 the list shows a closed request with a `Closing` task as active (M-CARDS-13).
- **Evidence** (at `3fc0370ea`):
  1. The last task T of request R starts ending (`Finishing`, row `Closing`, `crates/domain-model/src/lifecycle.rs::kept_lifecycles_agree_with_journals`; `over()` is true, `with_execution_instances`). `RequestTasksOver` goes out in that commit (`crates/domain-rules/src/rules.rs::apply`) and the orchestrator's `CloseRequest` passes, since its guard only refuses tasks that are not over (`apply`). R is closed while T still ends.
  2. `clear_guard` takes R: `closed_with_tasks_still_ending` (`crates/domain-model/src/guards.rs::closed_with_tasks_still_ending`) is true for a closed, uncleared, non-message request whose tasks are all over and one of them not terminal; `ClearCompleted` sets `cleared` (`crates/domain-rules/src/rules.rs::apply`). The action is offered on the Completed section whenever it lists anything (`crates/views/src/task_lists.rs::list`, `crates/domain-model/src/projection.rs::clear_completed_action`).
  3. The list: `bucket(R)` is `Active` because T is not terminal (`crates/views/src/task_lists.rs::bucket`), and `task_bucket(T)` is `Active` (`task_bucket`); R's header reads «Active» (`request_state`, `request_state`). Before the clear R was already in the active list, not in Completed.
  4. When T reaches `Done`, `bucket(R)` becomes `Cleared` (`bucket`) and `task_bucket(T)` too (`task_bucket`): R and T leave every section without ever appearing in Completed.
- **Minimal sequence**: 1) requests R (task T) and R2 (task T2, `Done`, so Completed has an entry); 2) T is accepted and starts its cleanup (`Finishing`); 3) the orchestrator closes R; 4) the user presses «Clear completed»: R2 and R are cleared; 5) the list still shows R and T as active; 6) T ends: R and T disappear.
- **Impact**: the user cannot find the outcome of R in Completed; the clear acted on a row they saw as active.
- **Deterministic test and ablation**: a pure domain test in `crates/domain-model/src/tests.rs` (fixture with R closed and T `Closing`, plus a `Done` task in another request): `ClearCompleted { seen }` must leave R uncleared. Today R is cleared. A views test in `crates/views/src/tests.rs` next to `every_open_task_is_in_exactly_one_block_whatever_its_request_says` (`every_open_task_is_in_exactly_one_block_whatever_its_request_says`): after T is `Done`, R is in the Completed section. No clock. Ablation: restore `|| self.closed_with_tasks_still_ending(r)` and see both fail.
- **Expected fix and files**: drop `closed_with_tasks_still_ending` from `clear_guard`: the request reaches Completed when its last task ends and the next clear takes it, which is what the list shows since #536. It also removes the usual way a request becomes cleared while it still holds a task (one entry of F-STORE-7). Files: `crates/domain-model/src/guards.rs`, tests.

### Hypotheses

#### H-CARDS-1 · The plan slot withdraws a card held by a hook
`replaceable` refuses to replace a hook card (`crates/domain-model/src/checks.rs::replaceable`), but `slot_holders` (`slot_holders`) withdraws any open card of the task's `Plan` slot, whatever the author and even if it is in `holds`. A held plan (`HoldHook{Plan}` with `Plan` content, `crates/daemon-engine/src/domain_holds.rs::hold_card`) would be withdrawn without an answer if another card with `Plan` content reaches the same task. Missing: who can create today a non-held card with `Plan` content (MCP passes the content through `unplan_content`, `crates/cli-mcp/src/mcp.rs::attach_card`; the orchestrator or the HTTP route remain) and what the Claude hook does when its card appears withdrawn (does it deny or wait forever?).
- **Status: moot**. The held plan card came only from the `claude --bg` mod's `ExitPlanMode` hook (`HoldHook{Plan}`), removed on 2026-12-08 with the rest of the bg path (M-ENGINE-26), together with `domain_holds::ask`, which opened every held card: no production code issues `HoldHook` any more, only tests do.

#### H-CARDS-2 · Alondra problems that outlive their task and reappear when it is reopened
`retire_cards_of_ended_tasks` only withdraws questions whose author is not System (`unanswered_card`, `crates/domain-model/src/checks.rs::unanswered_card`) and `finish_task` withdraws nothing (`crates/domain-model/src/lifecycle.rs::finish_task`); `cancel` withdraws only closing/start problems and the journal's cards (`crates/domain-rules/src/rules.rs`). An open `system:*_problem` on a Done task is still `open()` (hidden because the inbox requires an active task, `crates/domain-model/src/projection.rs::item`) and would come back to the inbox with `ReopenTask` (`crates/domain-rules/src/rules.rs::apply`, which does not touch it). The contract says `task_ended` for all of them, but `Contract.retires` is not applied (`crates/domain-model/src/card_contract.rs::catalog_table`). Missing: which system problems can still be open when the task reaches Done and whether any daemon sweep withdraws them ("resolved").

#### H-CARDS-3 · Changes requested during an already claimed merge are lost when the merge lands
`SubmitFeedback{Changes}` invalidates all authorizations even if one is `Claimed` (`crates/domain-rules/src/rules/request_rules.rs::write_system_card`) and `feedback_guard` does not look at attempts in progress; if GitHub completes the merge, `ObservePrState{Merged}` confirms it anyway (`crates/domain-rules/src/rules.rs::apply`) and the delivery is settled (`settled` only waits for `Reply` answers, `crates/domain-rules/src/rules.rs`), so the task ends with the user's changes undone and the node receives both "changes" and "PR merged". Missing: check in `engine-github` whether the merge executor rereads `valid` after claiming and whether the task really ends with that feedback pending.

#### H-CARDS-4 · Retrying a non-blocking `ask` with another `interaction_id` duplicates the card
R8 only deduplicates notices (`repeated_notice`, `crates/domain-model/src/checks.rs::repeated_notice`) and R5 only blocking questions; a blind retry after losing the reply creates two equal cards. The MCP instructions ask to inspect before repeating, so it depends on the model. S3.

#### H-CARDS-5 · Second Done card after reopening a request
`AdoptOpenPr` reopens the request and deletes its answer (`crates/domain-rules/src/rules.rs::apply`) but leaves its Done card; when it closes again, `write_system_card` appends `-` to the id and writes another (`crates/domain-rules/src/rules/request_rules.rs::write_system_card`). Cosmetic; missing: how the apps display it.
**Re-checked after #536** (at `3fc0370ea`): still a hypothesis, with a second writer of the same reset. `reopen_requests_with_open_tasks` (`crates/domain-rules/src/rules/transition.rs::reopen_requests_with_open_tasks`, run after every command at `prepare_transition`) clears `closed` and `answer` of any closed request that holds an open task, and also leaves the Done card (nothing withdraws a `RequestDone` card when its request reopens; `tell_it_is_done` only skips when the orchestrator itself wrote an information card, `orchestrator_told` `orchestrator_told`). The paths that reach it in a database this release wrote are still only `AdoptOpenPr` (`apply`); `ReopenTask` needs an open request (M-CARDS-10). Refreshed refs: `write_system_card` `write_system_card`. Missing, as before: how the inbox and the apps show two Done cards of one request.
**Fixed by #849**: the reopening still leaves the Done card, but when the request closes again `tell_it_is_done` retires every earlier unwithdrawn `RequestDone` card of the request before writing the replacement, and writes nothing when the outcome is identical (`crates/domain-rules/src/rules/request_rules.rs::tell_it_is_done`); a request never shows two Done cards.

## Engine: admission, host ownership, machine watch and transports (`ENGINE`)

Scope: the engine that drives nodes, audited at commit `1567967b9`. Read end to end:
`crates/engine-admission/src/admission.rs`, `pauses.rs`, `engine-ports/src/admission.rs`;
`crates/engine-sdk/src/sdk_owner.rs` (take/adopt, `Owner`, `Owners`, `retake`/`take_again`, `take_all`,
`launch_admitted`, `start_bound`), `account_move.rs`, `provider_transition.rs` (phases and `advance`),
`ended_hosts.rs`, parts of `host_folders.rs`, `task_closer.rs` (`close_sdk_node`), `auto_launch.rs` (admission step); `crates/daemon-engine/src/obligation_watch.rs`,
`usage_pause.rs` (parts), `node_close.rs`, `gate.rs`, `wiring.rs` (`AdmissionEngine`), `start_failures.rs`.
Second pass: `machine_watch.rs`, `disk_peaks.rs`, `launches.rs` (M-ENGINE-11..17), and
`engine-live`, `engine-kernel/domain_runtime*`, `domain_transport.rs` (M-ENGINE-18..27). H-ENGINE-1 was
confirmed and is now F-ENGINE-12. The overlap of each finding was checked against the related-coverage notes
and the open-issues list.

Paths that are about to change (the Bazel layers work (phase 4d-runtime)): `DomainRuntime::of`
(`crates/engine-kernel/src/domain_runtime.rs`, used by `daemon-engine/src/wiring.rs`). Phase 5f replaced
`crates/engine-sdk/src/sdk_owner/worker.rs` with the `AgentProvider` port (`crates/engine-ports/src/agent_workers.rs`)
and made `crates/engine-kernel-api/src/sdk_backend.rs` ask versions through `AgentHost::run`; neither changes a state or
a transition. No finding below depends on them; the proposed tests use `Admission`, `Owners` and the test doubles,
which do not move.

### M-ENGINE-1 · Admission gate (composite, implicit)

```toml state-machine
id = "M-ENGINE-1"
code = ["crates/engine-admission/src/admission.rs::Inner", "crates/engine-admission/src/admission.rs::Saved", "crates/engine-ports/src/admission.rs::Pauses"]
truth = ["memory", "file:admission.json", "sqlite:launch_queue", "sqlite:auto_launches", "sqlite:start_retries", "sqlite:launch_refusals", "sqlite:task_priorities"]
```

- **Kind**: composite, implicit. **Defined in**: `crates/engine-admission/src/admission.rs::Inner` (`Inner`),
  `Saved` (`Saved`), `crates/engine-ports/src/admission.rs::Pauses` (`Pauses`).
- **Source of truth, split over four places**:
  - in memory: `admitted: Vec<(Key, Millis)>`, `asking`, `at_work`, `granting` (the turns a look gives a slot whose
    `GrantSlot` the domain has not recorded yet), `permits` (M-ENGINE-33: the turns told to go on that have not
    reached their node, each with its carrier), `over` (the tasks the last
    look saw at work over the limit, which give their slot back at their next pause), `refused`, `told`,
    `telling` (the sessions whose owed word to carry on a caller is telling now, outside the lock);
  - the domain's `slot_since` of each task: it owns a slot since that revision, until it ends or waits for another
    task (`crates/domain-model/src/slot.rs::settle_slots`, at the end of every command). Whether it uses it or lends it
    is derived from its situation (`crates/domain-model/src/slot.rs::takes_slot`);
  - the domain's `command_runs`: a command Alondra started and that has not ended holds its task's slot
    (`crates/domain-model/src/node_machine.rs::runs_commands`, read by `DomainState::takes_slot`), whatever its node does;
  - `admission.json`: `last_admission`, `pauses.{owed, held, resumed}`; the `turn_waits` and `granted` of an older
    daemon are read once as the times their turns wait since, and give no slot;
  - the domain (SQLite): node pauses (`DomainState::paused_nodes`), which `lock_with` rereads on every lock
    (`crates/engine-ports/src/admission.rs`). `pauses.paused` is `skip_serializing`, so it is only read from old files;
  - the engine's SQLite: `launch_queue`, `auto_launches`, `start_retries`.
- **Copies and derivatives**: `Snapshot` (`Snapshot`), `LivePacing` (`crates/engine-ports/src/admission.rs`) and the slot count of the
  `ReadIndex` (`working_tasks`, `crates/engine-ports/src/admission.rs`).
- **States of a queue key** (`Key::{Task, Run, Resume, Turn}`):

| State | Encoding |
|---|---|
| Out | no entry in `asking`/queue, and no turn of the task waits (M-LIFE-22) |
| Waiting (start) | `asking[key]`, or a `launch_queue` row, or a pause that `returns()` |
| Waiting (turn) | the task is in the queue (M-LIFE-22), also when a command of the task waits to start and nothing of it holds a slot (`DomainState::commands_wait_for_slot`), even while its node closes (`DomainState::node_closes`), whose turns wait for no slot; a task held on its host-lost card never waits for a turn (`DomainState::held_on_lost_host`, checked by `gate_governs_in`) |
| Admitted (start/return) | `admitted` contains `(key, at)` and `now-at < IN_FLIGHT` |
| Turn granted | `granting ∋ task`, then the task owns its slot |
| Turn told to go on | `permits[task] = Carried`, covering `slot_waiters` (a command that waits to start is a waiter, `command:<run>:<index>`) (M-ENGINE-33) |
| At work | `at_work ∋ key` (return), or the task is in `working_tasks` |

- **Events**: `ask`, `may_take_turn`, `pass_at` (every `TICK` = 10 s, on `poke`, or on any domain change),
  `hold_back`, `pause_by_user`, `resume_now`, `hold_queued`/`release_queued`, `owner_ended`, `not_started`,
  `forget`.
- **Guards**: `hold_of`, then disk, then memory (`MacState::room`), then slots, then spacing (`crates/engine-ports/src/admission.rs`,
  `Paused`). A turn only needs a slot, and one whose task owns its slot, or that reads what the user wrote after the merge (`goes_on_without_a_slot`), needs no free one (`turns_to_grant`, `Reason`), except one whose host rested (`needs_a_host`): it goes on in a new process, so it also needs the room on the disk and in memory a start needs (`room_for_a_host`), and `turns_due` leaves it waiting, with its hold, when there is none.
- **Essential transitions**:

| From | Event [guard] | To | Effect |
|---|---|---|---|
| Waiting | `ask`/`pass` [head of queue, no hold] | Admitted | `last_admission`, disk `reserve_admission`; for `Resume`, `resume_locked` records the owed word, told once the lock is free (`deliver_owed`) |
| Admitted | [`now-at ≥ IN_FLIGHT` and, for a start, its launch no longer under way] | gone | `holds_slot` (F-ENGINE-1, fixed in `e7b898c30`) |
| Turn waiting | `grant_turns` [a slot is free and, if its host rested, `room_for_a_host` finds room on the disk and in memory] | Granted | the disk a resting task's host needs is reserved (`reserve_admission`); `turns_due`, `crates/engine-admission/src/admission.rs` |
| Turn waiting | `record_turn_holds` / `pass_at` [no slot, or no room for its host] | Turn waiting, held | `RecordTurnHolds` stores `slot`, `memory` or `disk` as the task's `turn_held` (`turn_holds`, `record_holds`), which reads as the reason `turn`, `memory` or `disk` |
| Turn waiting [owns its slot, its host rested (`needs_a_host`), no admitted return] | something is told to the task (`take_if_unowned`) | Turn waiting | no host starts: `waits_for_slot` says it waits, whether or not a look recorded a hold yet, and the next look decides on the Mac's room |
| not in the queue [the task goes on with no word of the gate, as work after its merge: `crates/domain-model/src/node_machine.rs::goes_on_without_the_gate`] | its card or stall case is answered (`crates/engine-sdk/src/sdk_owner.rs::answered_without_the_gate`) | not in the queue | no look would bring it a host, so whoever answers has one take its session over (`take_if_unowned`) |
| Granted | `GrantSlot` recorded [nothing holds its execution] | Told to go on | the task owns the slot and leaves the queue (M-LIFE-22); a permit names its carrier (M-ENGINE-33) |
| Turn waiting [no host, and something holds its execution (`ExecutionHold`)] | a look of the gate | Turn waiting | no permit; the hold pokes the gate when it ends |
| Turn waiting | `grant_turns` / `may_take_turn` [`carries_its_slot`: the task owns a slot, or a command of it runs; if its host rested, only when `room_for_a_host` finds room] | Told to go on | `go`, without the queue and without counting the task twice |
| Turn waiting [owns no slot, its pull requests merged and the user wrote to it since: `goes_on_without_a_slot`] | `grant_turns` / `may_take_turn` [if its host rested, only when `room_for_a_host` finds room] | Told to go on | `go`, without the queue and without counting the task; a command of it waits until that turn ends, and then for a slot |
| Told to go on (command) | `may_run_commands` | out | the command starts (`crates/command-runs/src/runs.rs::Runs::reconcile`); `go_on` bumps the `turn` watch, which wakes the command loop |
| (owns a slot, over the limit) | `return_slots` in `pass_at`, `ask` or `may_take_turn` [`at_a_pause`: its turn ended and no command of it runs] | (owns none) | `ReturnSlots`; what it goes on with next waits for its turn |
| Told to go on | [domain stops waiting, or more waits than it was told] | out | `grant_turns` |
| Told to go on | `owner_ended` (the carrier ended without handing the input) | Turn waiting | the owner reads as ended in the same hold of the mutex (`ends`), so a turn let go on after it is the next owner's (`crates/engine-admission/src/admission.rs`) |
| Return admitted | `carries_slot_over` [≤ `IN_FLIGHT`] | Taken | (`crates/engine-ports/src/admission.rs`) |

- **Rejected**: returned as a typed `Err(Hold)`. A return that the domain rejects stays in `refused` with the
  revision of its lifecycle (silently, only a log).
- **Invariants**:
  - enforced: the check and the reservation happen under the gate mutex, on a state read under it (`ask`,
    `pass_at`);
  - enforced: one slot per task, with its age, because both are the one state of M-LIFE-22;
  - assumed: "a reservation has no timer" (doc), which does not hold (F-ENGINE-1).
- **Persistence and restart**:
  - lost: `admitted`, `granting`, `permits`, `over`, `asking`, `at_work`, `refused`, `telling` (the first look finds
    `over` again);
  - survive: `held`, `resumed`, `owed`, and the slot each task owns, its host and the time its turn waits since
    (domain, M-LIFE-22);
  - pauses are rebuilt from the domain.
- **Concurrency**:
  - one `RuntimeMutex<Inner>` protects the gate;
  - `record_holds` sends `RecordTurnHolds` outside the mutex, so each map of holds carries the place of its reading, taken holding the gate (`next_hold_reading`), and one read before another already recorded is dropped (`holds_recorded`): a stale map never replaces a newer one;
  - the `run` loop is a tokio task and **waits inside `pass_at` for the whole launch** (`crates/engine-ports/src/admission.rs`), so while it
    launches there is no `grant_turns`, `to_halt` or `take_working_unowned`;
  - `may_take_turn` is called by the owner threads; `ask` is called by `auto_launch`, `domain_schedule_runner`,
    `provider_transition::admitted` and `launch_from`;
  - the word to carry on is never told under the mutex: telling an Agent SDK node commits a `TellNode`,
    whose observer can take over a node whose host closed and ask the same gate for a slot
    (`waits_for_slot`). `resume_locked` only records the word in `owed`; `deliver_owed`, called by `ask`
    after a `Resume` and at the end of every `pass_at`, takes the owed sessions into `telling` under the
    lock, tells them with the lock released, then removes each told word that did not change meanwhile.

### M-ENGINE-2 · Node pause, gate side (explicit in the domain, mirrored in the gate)

```toml state-machine
id = "M-ENGINE-2"
code = ["crates/engine-ports/src/admission.rs::Reason", "crates/engine-ports/src/admission.rs::Cleanup", "crates/engine-ports/src/admission.rs::Paused", "crates/engine-admission/src/admission.rs::hand_pauses"]
truth = ["derived"]
```

- **Kind**: explicit in the domain, with a mirror in the gate. **Defined in**: `Reason`
  (`crates/engine-ports/src/admission.rs::Reason`), `Paused::returns` (`returns`), `Cleanup` (`Cleanup`) and `pauses.rs`.
- **Source of truth**: the domain (`NodeEvent::Paused/Resumed/PauseCleanup/PauseReleased`,
  `crates/domain-model/src/node_machine.rs::node_next`, `crates/domain-rules/src/node_machine.rs::move_node`). The gate translates with `hand_pauses`
  (`crates/engine-admission/src/admission.rs::hand_pauses`).
- **States**:
  - `Memory` (legacy only), `Declared`, `Usage` (legacy only), `ByUser`, `ApiError`, `Disk`;
  - cleanup `Pending → Done`, `TERMINATE_AFTER` after the pause began, on a node that does not run through the Agent
    SDK (`crates/engine-admission/src/pauses.rs::clean_up`); nothing is signalled any more. `Terminated` is only read back from an older daemon's state;
  - extras in the gate: `released`, `resumed[session]` and `owed[session]`.
- **Transitions**:

| From | Event [guard] | To | Effect |
|---|---|---|---|
| paused | `returns()` / `resumed` [not a `Disk` pause whose turn an owned host still runs; not a `Declared` pause whose task has running work (`runs_own_work`), unless the user resumed it] | queued as `Key::Resume` | |
| queued | admitted | running | `resume_locked` removes the pause; `hand_pauses` emits `Resumed` |

- **A `Disk` pause and the turn it lets end**: the floor holds only the next turn, so a `Disk` pause
  whose task reads `Working` or `OwnWork` stays out of the queue while that turn runs
  (`turns_held_for_disk`). It counts as running only while an owner of this daemon runs the node's
  host (`host_runs`, `admission.rs`). A host that died mid-turn leaves the task reading `Working` with
  nothing to end it, and the SDK owner gives up quietly on a paused node (`give_up`): that pause goes
  back to the queue, the disk's room admits it, and `hand_pauses`' `Resumed` takes the session over
  (`take_if_unowned`), or puts the host-lost card when that fails (#726).

- **Divergences observed**:
  - on SDK nodes, `hand_pauses` does not forward `PauseCleanup` or `PauseReleased` to the domain (`hand_pauses`), so
    `release_declared` (`release_declared`) has no effect. Harmless today because `returns()` ignores `released`;
  - the `resumed` entry is deleted in `resume_locked` (`resume_locked`) **before** it is known whether the domain
    accepts `Resumed` (see H-ENGINE-3).
- **Timers**: `TERMINATE_AFTER` = 10 s (`crates/engine-admission/src/pauses.rs::TERMINATE_AFTER`): marks the cleanup of a
  pause of a node outside the Agent SDK done; it stops and signals nothing, so no fact is decided by it.

### M-ENGINE-3 · Queued start paused by the user (implicit, across two stores)

```toml state-machine
id = "M-ENGINE-3"
code = ["crates/engine-admission/src/admission.rs::hold_queued", "crates/engine-admission/src/admission.rs::release_queued"]
truth = ["sqlite:launch_queue", "sqlite:task_queue_pauses", "file:admission.json"]
```

- **Kind**: implicit. **Defined in**: `hold_queued` (`crates/engine-admission/src/admission.rs::hold_queued`), `release_queued` (`release_queued`)
  and `Pauses.held`.
- **States**:
  - `Queued`: a `launch_queue` row in SQLite, or `asking` with a plan;
  - `Held`: `held[task]` in `admission.json`, no row;
  - `Back`: the row again.
- **Source of truth**: two stores with no common transaction (F-ENGINE-3).
- **Terminals**: none. Nothing deletes `held` when the task ends.
- **Since `e7b898c30`**: one domain fact, `Task::paused_in_queue`, written by `PauseQueuedTask` and
  `ResumeQueuedTask`; the launch keeps its `launch_queue` row, `queued_launches` and `still_waits`
  skip a paused task, and closing the task clears the fact. `Pauses.held` is only read from an
  older daemon's file and handed to the domain once.

### M-ENGINE-4 · SDK host ownership per task (composite, implicit)

```toml state-machine
id = "M-ENGINE-4"
code = ["crates/engine-sdk/src/sdk_owner.rs::Owners", "crates/engine-sdk/src/sdk_owner.rs::Driver", "crates/engine-sdk/src/sdk_owner.rs::take_over_unowned"]
truth = ["memory", "sqlite:provider_execution_owners"]
```

- **Kind**: composite, implicit. **Defined in**: `Owners` (`crates/engine-sdk/src/sdk_owner.rs::Owners`), `Driver` (`Driver`),
  `Owner` (`Owner`) and the owner generation in the store (`crates/store-sqlite/src/owner.rs::adopt`;
  `reserve_owner` does a compare-and-swap). Also the folder's `host.lock` and the `stopped-by-alondra` mark.
- **Turns**: `take_if_unowned` answers with a carrier (`Owner`, or `Takeover`: a launch, retake or transition under
  way) or with the `ExecutionHold` that keeps a host from taking the turn (M-ENGINE-33). A launch or retake that
  ends with no owner calls `owner_ended`, and the end of each hold pokes the gate.
- **States per task**:

| State | Encoding |
|---|---|
| No owner | no unfinished `Owner` for the agent, `in_hand` = 0, no live `retakes`, no move/transition holding it |
| In hand (launching/taking) | `in_hand[task] > 0` (a counter, **not exclusive**) |
| Taking (exclusive) | `taking_over ∋ task` (`crates/engine-sdk/src/sdk_owner.rs::TakeoverTurn`): `take_over_unowned`, `take_again`, `adopt_for_transition` and the closer's `end_unless_taken_over` hold it |
| With owner | `Owner` in `held`, thread alive, `ended=false` |
| Released (idle_release) | `lifecycle.host_released()` and the `Owner` finished |
| Waiting for space | `waiting_for_space ∋ task` |
| Lost | the orchestrator's case (`cannot_start`, M-LIFE-23), the sign-in card of a refused account, or the card of a new session whose launch was refused too, + `host_losses_told` |

- **Lost holds until something changes**: a task that cannot start, or held on the sign-in card of its account (a `Pause`
  card of the user that offers `RETAKE`), does not pass the gate (`crates/domain-model/src/node_machine.rs::gate_governs_in`), so no
  input of it waits for a slot, and no host takes it over (`crates/engine-sdk/src/sdk_owner.rs::takeable`). Before, its re-queued
  input was started at once and a session that could not be resumed was retried several times a second, without end. The
  ways out of a task that cannot start are those of M-LIFE-23; those of the sign-in card, the user's answer (`retake_lost` →
  `retake_manually`) and a message of the user (`TellNode` settles the card first). Test:
  `sdk_owner::tests::a_task_that_cannot_start_is_not_taken_over_by_the_gate_until_something_changes`.

- **Waiting for space, from a takeover or a replacement**: a takeover (`not_taken`) or the `Owner`'s own
  `replace_ended_host` whose failure is a full disk (`Failed::no_space`, an `ENOSPC` while binding the new host)
  puts the task in `waiting_for_space` with no card. The `Owner` does it only while the task still runs on its node
  (`runs_on`), after `end_dead_host_claims`; any other failure of the replacement goes to `give_up`. The machine
  watch's sample that measures space again takes it over (`retake_waiting_for_space`) with a host that resumes the
  same session. Tests: `sdk_owner::tests::a_takeover_the_full_disk_refused_waits_for_space_and_then_resumes_the_same_session`,
  `sdk_owner::tests::a_replacement_the_full_disk_refused_waits_for_space_and_then_resumes_the_same_session`.

- **Lost for want of a sign-in** (Antigravity): when the host's last batch carries the `authentication_required`
  code of `alondra/accountBlocked`, or of `alondra/inputRefused` before `agy` took the input
  (`crates/provider-antigravity/src/context.rs::signed_out`), the `Driver` keeps `native_signed_out` for that host only
  (memory, recomputed from the host's next batch) and `lost_on` sends `RecordHostLost { signed_out: true }`. The rule
  (`crates/domain-model/src/lifecycle.rs::record_host_lost`) marks the task's account signed out, so no new work starts on
  it, and words the host-lost card as a sign-in problem (`SystemCard::HostLost { signed_out: true }`); its way out
  is the same retake. A stored command or card without the field reads `false`.

- **Paths that create or adopt a host**:
  - `start_bound` / `launch_prepared` (`crates/domain-model/src/lifecycle.rs`, `crates/domain-model/src/lifecycle.rs`);
  - `launch_admitted` (`crates/domain-model/src/lifecycle.rs`);
  - `take_host_into` (`crates/domain-model/src/lifecycle.rs`), through `adopt`, `end_unowned_host`, `end_unless_taken_over`,
    `end_and_claim_unowned_host` and `adopt_for_transition`;
  - `take_all` (`crates/domain-model/src/lifecycle.rs`) and `adopt_all`;
  - the `Owner` itself with `replace_ended_host` (`crates/domain-model/src/lifecycle.rs`);
  - `account_move::admit/finish` and `provider_transition::{start_target, advance}`.
- **Exclusion guards**:
  - `unowned()` (`crates/domain-model/src/lifecycle.rs`), which only the retake paths consult (`to_take`, `retake_waiting_for_space`,
    `wake_released`);
  - `TakeoverTurn`, held by the two takeovers (`take_over_unowned`, `take_again`), by `adopt_for_transition` and
    by the closer ending a host no owner holds (`crates/engine-sdk/src/sdk_owner.rs::end_unless_taken_over`), which waits for a takeover under
    way and ends nothing when it left the task an owner;
  - under the `TakeoverTurn`, `take_again` and `take_over_unowned` check `owned_now` again: an owner of this
    daemon that does not read as ended holds the node's host, so nothing is taken over;
  - `owner_ended` (`crates/engine-sdk/src/sdk_owner.rs`), which the owner's thread asks once it ended, takes the
    task over only while `still_working_unowned`: `in_hand` first, then `reads_as_working` on the current state,
    and retakes only if the task still reads as working once `RecordOwnerEnded` is committed.
    An owner leaves `in_hand` (drops its `Driver`) only after `give_up` committed the host-lost card, so a task let go of
    already reads as held for the user and is not taken over: a takeover there would adopt the ended host and
    record `HostEnded` after the card's pause, so the crash report would name `session-ended` instead of
    `not-resumed`, and a Claude task would be resumed with its card answered as «Try again». A task whose host was released is not working
    unowned either: an owner that closes a resting host records the release before it reads as ended, so an
    input told in between reads as `Starting` while it waits for a slot. `still_working_unowned` reads
    `host_released` and leaves it to the gate, whose look takes the session over (`take_if_unowned`); without
    it the ending owner took the node over past the node limit;
  - `Driver::end_hold` ends what the owner held (the hold of its host on the task's slot, the live view of its
    host, its host's folder and, unless it rests, its context) before the owner reads as ended: the gate's
    `owner_ended` marks it ended holding the gate mutex. The owner that closes a resting host and the one that
    gives its task up as lost read as ended while their `Driver` still lives; a look of the gate in between grants
    the next turn and has the session taken over, and the old `Driver`'s drop used to withdraw that turn and end
    the live view of the node the next host held. Its drop now ends nothing it already ended;
  - the store's CAS generation, which is the only universal barrier.
- **Copies and derivatives**: `add_sdk_owner` (`crates/domain-model/src/lifecycle.rs`) keeps **every** unfinished `Owner` of the same agent.
  It does not prevent duplicates.
- **Persistence and restart**:
  - `adopt_all` ends the hosts of finished tasks and takes the rest in parallel;
  - the drivers hold `in_hand` (`Driver::new`, `crates/domain-model/src/lifecycle.rs`) until `add_sdk_owner`, so the window between
    `take_all` and `add_sdk_owner` is covered.
- **Re-checked after #505** (at `3fc0370ea`; refs: `Driver` `crates/engine-sdk/src/sdk_owner.rs::Driver`, `Owner` `Owner`, `Owners`
  `Owners`, `Driver::new` `new`, `add_sdk_owner` `add_sdk_owner`, `take_sdk_owner` `take_sdk_owner`): each `Owner`
  now shares one `Handoffs` gate with the driver of every host it runs (`Handoffs`, `Handoffs`; field `Driver`, copied
  into the `Owner` at `Owner`, carried to the next driver by `replace_ended_host`, `replace_ended_host`). The gate is per
  `Owner`, not per agent: two live `Owner`s of the same agent (F-ENGINE-12, branch 2) have two gates.
- **Superseded owner** (26 November, edit_bench under load): an `Owner` whose node is no longer the one its task runs
  on (the task was cancelled, kept by the user and reopened, so the task has none or a new one) ends instead of
  replacing its host or recording a loss (`Driver::superseded`, checked in the `Owner` loop before
  `host_to_replace`). That look alone left a window: the owner's step fails once its task is cancelled, while the task
  still reads its node, and the task may be reopened and run on a new one before the replacement takes anything.
  `adopt` took the task's current execution, so the late owner revoked the new node's owner (`StaleOwner`), leaving a
  «host lost» card on the new execution. So an owner takes again, or records as lost, only its own node, judged where
  it writes: the reservation of `take_host_into` refuses inside its transaction when the task no longer runs on that
  node (`replace_ended_host` and `end_dead_host_claims` name it), `give_up` leaves everything of the task alone then,
  and `RecordHostLost` carries the node, which the domain refuses once the task runs on another one or on none.
  Retakes by task (`take_again`, `take_all`) name no node: they take whatever the task runs. Test:
  `auto_launch::tests::the_owner_of_a_kept_node_never_takes_over_the_node_the_reopened_task_runs_on` (a hook,
  `before_replacement`, holds the old owner between its look and its replacement).
  A host that closes while a change of role or account holds the task's execution (`pending_selection` set) is not an
  outage: that change takes the ended host over itself, so `record_host_lost` records nothing and puts no pause card. A
  pause card there refused every admission of the next execution (`Admit` refuses an open pause), and the change
  aborted. Test: `stage_tests::a_host_that_closes_while_the_task_hands_over_does_not_pause_it`.
  The owner does not report it either: when the hold of that change (`provider_transition::holds_execution`) is all
  that keeps it from putting a new host in place of its own (`Driver::host_to_replace_unheld`), it steps aside with
  no `RecordHostLost`. Reported once the change of role waited on its own `StageStartRefused` card (`refused`), the
  loss put a host-lost card on top of it for a host nobody was to replace. Test:
  `sdk_owner::stage_tests::an_author_whose_host_dies_while_it_owes_its_change_of_role_raises_no_lost_host_card`.

Silent filesystem recovery (M-ENGINE-31) uses the same retake ownership. It removes only the owner
whose host matches the sampled process birth identity, stops it, and then queues the specific reason
before the same native session resumes. A user or capacity hold is checked before scheduling, before
stopping and after stopping; a pause arriving during the stop owns the next resume. The per-task retake
reservation prevents two samples from replacing the same host concurrently.

### M-ENGINE-5 · `Owner` thread loop (explicit in code)

```toml state-machine
id = "M-ENGINE-5"
code = ["crates/engine-sdk/src/sdk_owner.rs::Owner", "crates/engine-sdk/src/sdk_owner.rs::Driver"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `crates/engine-sdk/src/sdk_owner.rs::commit_observation`.
- **States**: `Stepping`, `Releasing` (`release`/`releases`), `Replacing` (`replacement`, `relaunches`,
  with `RELAUNCH_WAITS` waits of 2 s to 300 s), `Lost` (with `lost()`), `Stopped`/`Crashed`.
- **Terminals**: `ended=true` or the thread finished. Nothing reopens them: a new `Owner` is another instance.
- **Deadlines outside the policy**:
  - `opening_deadline` = `OPENING_TIMEOUT` (120 s, `crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT`): after that time a host
    that did not open its session is replaced;
  - `RELAUNCH_WAITS`: the wait before each replacement host.
- **Replacing ends by facts**: `host_to_replace` looks at the host, and the replacement records its end and asks the domain
  what follows the failures in a row (M-LIFE-23): the same session, a new one
  (`crates/engine-sdk/src/sdk_owner/session_recovery.rs::before_launch`), or none, with the orchestrator's case.
- **Replacing asked by the lifecycle**: when the lifecycle's last contradiction recovery asked for a new host
  (`TaskLifecycle::replaces_host`, M-LIFE-4) and the owner has not put one in place for it yet (`requeued`), the owner
  stops the current host itself and enters `Replacing`, so a host that resumes the same session takes its place
  (`crates/engine-sdk/src/sdk_owner.rs::step_once`). The host's end clears `replaces_host`, so it happens once per recovery.
- **Opening deadline since #541** (at `68770a298`): the deadline is `OPENING_TIMEOUT` = 120 s, a constant of its own
  (`crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT`; `Driver::new` no longer takes `io_timeout_seconds`, `new`). It is armed when an input is
  offered to an unopened session (`dispatch`) or on adopting one with a pending input (`take_host_into`), cleared once the
  session opened (`opening_overdue`, `opening_overdue`). Past it, `step_once` first reads what the host already wrote
  (`readable(Duration::ZERO)` → `observe`, `step_once`) and only gives the host up when nothing is waiting
  (`step_once`). So a host whose session opened just before the deadline, with the frame not yet read, is no longer
  replaced. Each look reads one batch and checks again, so a host that kept writing frames that do not open the
  session would postpone its replacement while it writes; the host emits no periodic frame
  (`agent-host/persistent-main.ts::main` only watches its lock), so that stays bounded by what the native process
  writes. A read error counts as nothing waiting (`unwrap_or(false)`).
- **Handoff gate (since #505, at `3fc0370ea`)**: `Owner::spawn` `crates/engine-sdk/src/sdk_owner.rs::spawn` (loop `Owner`),
  `Owner::end` `end`.
  - **State**: `HandoffState { stopping, handing, stop_waits }` under a mutex with a condvar (`HandoffState`).
    `stopping` only goes from false to true and never back: an `Owner` that started stopping hands nothing more.
  - **Handing**: `dispatch` (`dispatch`) and `control` (`control`) call `begin()` first (`dispatch`,
    `control`). With `stopping` set they put the permit back at the front of the queue, claim nothing and return
    `Ok`; the loop then sees `told()` (set before the gate is closed) and leaves. Otherwise `handing = true` until the
    `Handing` guard drops at the end of the call, a panic's unwinding included (`Handing`). The whole claim →
    record → `submit` → receipt sequence, and `session_refresh::refresh`, run inside it.
  - **Stopping**: `Owner::end` sets `stopped`, marks the stop as Alondra's, wakes the seals, then `Handoffs::stop`
    (`begin`) sets `stopping` and waits while `handing`; only after that does it ask the host to end (`request` or
    `request_after_interrupt`, `stop`) and join the thread. Every external stop goes through it: `stop_sdk_host`,
    `close_sdk_host`, `halt_sdk_host` (`halt_sdk_host`), `stop_sdk_owners` (`stop_sdk_owners`) and `Drop for Owner`
    (`close`). `crash()` does not (it stops nothing on purpose, `crash`).
  - **Bound of the wait**: one handoff, that is the provider's write and receipt deadline (`io_timeout`, at most 300 s,
    `crates/provider-host/src/adapter.rs::deadline`), plus the store writes and the refresh file I/O inside the
    gate (a provider whose receipt comes only after its native opens, Codex or Antigravity, waits for it as long as
    the host lives). No caller holds the store or `Owners.held` while it waits (the list is released before stopping,
    `take_sdk_owner`; the closer and `close_hosts_of_ended_nodes` call it from a blocking task or a thread of their
    own, `crates/engine-sdk/src/task_closer.rs::close_sdk_node`, `crates/engine-sdk/src/sdk_owner.rs::close_hosts_of_ended_nodes`), and the old `join` already waited for everything the
    thread does, so the gate adds no lock cycle.
  - **After an interrupting stop (`close`, `halt`)**: once its loop ended, the owner thread reads and commits what the
    host still says (`Driver::settle_interrupt`) until the host closes, so the turn's interrupted result is recorded
    however long the host takes to write it; it used to drop the connection after one `WAKE`. While it settles (`settling`), an acknowledgement that cannot reach the host, which may already have ended, does not stop the reading: the owner commits every event the host left until the host's end (M-PROV-5). Outside settling, an acknowledgement that finds the host disconnected or unreachable marks the host closed, as a failed read does, so the owner replaces it. Before, the first failed acknowledgement ended the reading and the later events, such as the interrupted result, were never committed. A host still open
    `INTERRUPT_GRACE` (10 s) after the request, by the clock or by polls that found it silent, is killed and has no
    result to record; `driver.stop()` then waits for its exit as before. A plain `stop` reads nothing more.
  - **Not gated**: the owner thread's own stops (`driver.stop()` at the end of the loop, `spawn`, and inside
    `replace_ended_host`, `replace_ended_host`), which run on the same thread after the handoff ended; and a second live `Owner` of
    the same agent (F-ENGINE-12).

### M-ENGINE-6 · Account move (explicit, disabled)

```toml state-machine
id = "M-ENGINE-6"
code = ["crates/engine-ports/src/journal/account_move.rs::Step", "crates/engine-sdk/src/account_move.rs::advance", "crates/engine-sdk/src/account_move.rs::finish", "crates/engine-sdk/src/account_move.rs::undo"]
truth = ["sqlite:account_move_steps", "sqlite:task_move_refusals"]
states = "crates/engine-ports/src/journal/account_move.rs::Step"
variants = ["Planned", "HostStopped", "Admitted", "Done", "Undone"]
terminals = ["Done", "Undone"]
```

- **Kind**: explicit. **Defined in**: `AccountMoveStep` `Planned → HostStopped → Admitted → Done | Undone`
  (`crates/engine-sdk/src/account_move.rs::stop`).
- **Current state**: `enabled()` always returns `false` (`enabled`) and `refused()` always returns `Some`
  (`refused`). Only historical journals are reconciled: `Planned`/`HostStopped` go to `undo` and `Admitted`
  goes to `finish`.
- **Observation**: a historical move in `Admitted` whose destination never showed `ResourceAvailable` makes
  `finish` fail in `require_started_destination` (`require_started_destination`, `finish`). That calls `lost()` on every `tick`:
  every 10 s and on every domain change, forever (`tick`). The move never reaches `Done` or `Undone`. The
  user only has the card to cancel it. Not counted as a finding because the result is as designed; it is noise
  and an unreachable terminal.

### M-ENGINE-7 · Provider/model transition (explicit)

```toml state-machine
id = "M-ENGINE-7"
code = ["crates/engine-sdk/src/provider_transition.rs::advance", "crates/engine-sdk/src/provider_transition.rs::pass", "crates/engine-sdk/src/provider_transition.rs::Transitions", "crates/engine-sdk/src/provider_transition.rs::destination", "crates/engine-ports/src/journal/provider_transition.rs::Phase", "crates/engine-sdk/src/sdk_owner/session_recovery.rs::before_launch", "crates/domain-model/src/session_recovery.rs::FreshSessionCause"]
truth = ["sqlite:provider_transition_steps", "memory", "sqlite:task_models", "sqlite:task_providers", "sqlite:task_selections", "sqlite:task_fresh_sessions", "sqlite:task_cancelled_new_sessions"]
states = "crates/engine-ports/src/journal/provider_transition.rs::Phase"
variants = ["Requested", "Draining", "SourceFenced", "ContextReady", "TargetAdmitted", "TargetReady", "Consumed", "Done", "Aborted", "Uncertain", "StartRefused"]
```

- **Kind**: explicit. **Defined in**: `Phase` validated in the store
  (`crates/store-sqlite/src/provider_transition.rs::append`) and `advance` (`crates/engine-sdk/src/provider_transition.rs::advance`).
- **States**: `Requested → Draining → SourceFenced → ContextReady → TargetAdmitted → TargetReady → Consumed →
  Done`. Also `Aborted`, `StartRefused` and `Uncertain`.
- **Source of truth**: a SQLite table. The fences (`EndedHost` with its lock held) live in memory
  (`Transitions.fences`) and are rebuilt with `ensure_fence`.
- **Rules**: any `Err` from `advance` leads to `abort()` in `pass` (`pass`), except once the target execution
  is admitted (`TargetAdmitted`, `TargetReady`, `Consumed`): the failure is then its host's, the change stays and
  the next look takes the host over again (`crates/engine-sdk/src/provider_transition.rs::target_admitted`), so an
  admitted execution is never left without a host and without a way out. Test:
  `stage_host_failure_tests::an_implementer_whose_host_cannot_launch_is_taken_over_once_room_returns`.
  `TargetReady → Consumed` needs a turn that took up the new execution's first input, or the same text sent again
  under another id after its host died (`crates/domain-model/src/lifecycle.rs::took_up`, which follows `HandoffResent` and
  `DoubtResent`). The host's observations record it (`observe_provider_transition`); when the host is already gone, the next
  look does (`crates/engine-sdk/src/provider_transition.rs::settle_taken_up`), so a change never holds an execution
  whose agent already worked. Tests:
  `stage_host_failure_tests::a_change_of_role_ends_when_the_new_agent_takes_up_its_first_input_sent_again` and
  `a_look_ends_a_change_of_role_whose_new_agent_took_its_input_up_and_has_no_host`.
  `Kind::Model` in transfer phases is always rejected: transfer is disabled.
- **`Kind::Refresh`**: a new session of the same account and model takes the task over from its
  records (`request_refresh`, `Anew`). Three kinds of cause request it. The prompt cache of a large
  conversation expired (M-ENGINE-25), with the conversation before it in a file. Or a launch found
  that the session cannot open (`crates/domain-model/src/session_recovery.rs::FreshSessionCause`): the
  launch check (`crates/engine-sdk/src/sdk_owner/session_recovery.rs::before_launch`, below) found Claude's transcript of
  the session gone or written from another folder (`TranscriptDeleted`, `claude_history::transcript`),
  or made the task's deleted work folder again from its branch (`WorktreeRecreatedFromBranch`) or from
  the remote's default branch (`WorktreeRecreatedFromBase{base}`); the older `missing_history` check of
  `session_refresh::refresh` keeps its three profile causes. Or four hosts in a row that resumed the
  session ended before Claude said anything (`ResumedSessionNeverStarted`, from the owner's
  `starts_anew_after_silent_hosts`, M-ENGINE-4). The last two kinds stage `RecordFreshSession` with the
  cause in the same owner transaction, kept in `task_fresh_sessions` and shown in the task's detail
  (`crates/views/src/tasks.rs`), with the new session's handover and no conversation file. `request_refresh`
  refuses them for a session that never started a turn (`ran_a_turn`): the launch check then records
  the cause itself and starts the new session with the task's mission as its first input
  (`Launch::StartsAnew`), with no change at all. While a change of the task's session is under way
  (`holds_execution`) the launch check neither recreates nor decides, and the input waits for it
  (`session_refresh::lost_history`); one whose earlier `Refresh` ended `Aborted` is asked for again by a
  later launch, with the cause the aborted change carried: `abort` stages `RecordCancelledNewSession`
  (the conversation the task was in, plus its `fresh_session` cause) before `AbortTaskSelection`
  clears `fresh_session`, and the task keeps it as `cancelled_new_session` (table
  `task_cancelled_new_sessions`). The launch check reads it (`session_recovery::cancelled_in`,
  `LaunchFacts::cancelled`) only while the task is still in that conversation and decides `Fresh`
  with that cause whatever the disk shows: a recreated folder exists by then and holds the
  transcript, and a session Claude never started in has one too, so without the marker the launch
  would resume them. A new request (`RecordFreshSession`) forgets it. The task never says a new session took over when none did. **The way out of an aborted new session**: `abort`
  (`crates/engine-sdk/src/provider_transition.rs::abort`), when it ends a `Refresh` that carries no conversation file (one asked for
  because the session cannot open, `Anew::Fresh`) that is not an abort for the task's own records
  (`own_records`, which raises no card but still leaves the marker: `new_session_not_started` is
  false in `crates/engine-sdk/src/provider_transition.rs::abort`) before its target host was admitted (`Requested`,
  `Draining`, `SourceFenced` or `ContextReady`), calls `crates/engine-sdk/src/sdk_owner.rs::new_session_cancelled`, which
  records the loss with `HostLostCause::NewSessionCancelled` once the abort is committed: the task cannot
  start, and the orchestrator has its case with the cause (M-LIFE-23). Nothing asks for the new session
  again on its own (the daemon's `pass` and a restart find no change open); one more try, on one of the
  events of M-LIFE-23, asks for it again with the remembered cause, as above. An abort after the target
  host started is counted by its owner
  (`give_up`), and a `Refresh` for an expired cache (`Anew::CacheExpired`) keeps
  its guard in `session_refresh::refresh`: it resumes the conversation instead.
- **A source that never ran a host** (`Draining → SourceFenced` by `source_unhosted`,
  `crates/engine-sdk/src/provider_transition.rs::source_never_hosted`): a task whose first host never wrote its bootstrap
  in the source's folder, which is still there, and with no claim left, has nothing that can still
  write, so there is no ended host to prove it. The step records `"unhosted": true` instead of a
  bootstrap digest (`crates/store-sqlite/src/provider_transition.rs::source_unhosted`), and the fence the
  launch check keeps (`keep_fence`) stands for the ended host it took over. A folder that is gone
  proves nothing.
- **The launch check** (`crates/engine-sdk/src/sdk_owner/session_recovery.rs::before_launch`, called by `start_bound` for a
  first host, by `take_host_into` for a replacement and a retake, by `adopt_of` for the takeover after a
  restart and by `launch_admitted`; a launch that carries the session on, a move to another account or a
  change of session, only makes the folder again: `keep_folder`) reads two facts before any host
  starts: the task's folder is on disk as a worktree (`stands`), and Claude's transcript of the session was written from it.
  A deleted folder, or one that is no longer a worktree, is made again with `Worktrees::recreate`
  (`crates/system/src/launch_worktree.rs::recreate`): `refs/heads/<branch>`, else `origin/<branch>` after a
  fetch, else a new branch from the remote's fetched default branch (the checkout's `HEAD` with no
  remote), and locked for its open task. Only what the remote answers decides that the branch is gone
  everywhere (`fetch_branch`): a remote that cannot be reached, or that does not answer within a
  minute, is `LaunchError::Remote`: a failure counted as any other (M-LIFE-23),
  never a new branch from the base made on a guess. When git cannot add the worktree, the task gets
  a new folder on the worktree volume, from its branch or from the default branch when its pull request merged,
  which the task records and a new session works in (`crates/engine-sdk/src/sdk_owner/session_recovery.rs::replace`); when that fails too it is
  `HostLostCause::WorktreeUnrecoverable`, one more failure in a row (M-LIFE-23). A full disk is waited out
  (`Failed::no_space`, M-ENGINE-12). **Concurrency**: one per-task mutex (`Owners::recovery_lock`)
  holds the whole check, so two launches at once (an owner replacing its host and the user answering
  «Try again») recreate the folder once and ask for one new session: the second finds the change under
  way. **Restart**: a change already recorded is advanced from its journal and the cause is read
  from the disk each time. The one fact held in memory is that the folder was made again, between
  making it and recording the change (`request_refresh`): a crash in that window finds the folder
  and Claude's transcript of the session, which is written from the same path, so the launch after
  the restart resumes the earlier session in the folder made again. **Answers not applied again**: an input waits
  for the change instead of resuming the old session, and the cause is read from the disk each time.
- **A session Claude never starts in**: the failures in a row of M-LIFE-23. The 3rd in the resumed session asks for a new
  one with the handover (`ResumedSessionNeverStarted`); the 3rd in the new one leaves the task in «Cannot start» with the
  orchestrator's case. The user gets no card.
- **A host launch Alondra refuses** (`AdapterError::LaunchRefused`, from `LaunchRefusal` inside the
  launch's `io::Error`, never its text): startup data empty or over 256 KiB fails the same way on every
  launch with the same session. A refused relaunch (`take_host_into`) or first host of an admitted
  execution (`launch_admitted`) goes to `session_recovery::launch_refused`, under the task's recovery lock:
  while a change of session holds the execution it steps aside; in an execution that ran a turn it asks
  for a `Refresh` with `FreshSessionCause::HostLaunchRefused{cause}` and puts no card; in one that ran no
  turn, as that new session's own, it gives up with `HostLostCause::LaunchRefusedAnew{cause}`, which aborts
  the change and puts the card «its host does not start even in a new session»
  with «Move to X» and «Cancel the task», never «Try again». A launch of a refresh's target that is
  refused in `start_bound` leaves the change at `TargetAdmitted`, and its next look takes it over again
  into that path. Its answer «Move to X» commits first and then runs `request_move`
  (`crates/engine-sdk/src/sdk_owner.rs::move_after_card`) from a thread of the daemon; a restart between the two leaves the
  task running on the same account with the card closed, so its launch is refused again and the card returns.
  The refusal adds nothing to the failures of M-LIFE-23. Any other launch that fails is one of those failures.
- **A move that defers its start** (`DeferTaskMove`, `store.deferred_move`): a task that rested when
  it moved (`ready_in` false) is left at `Done` with no execution until a later `pass` starts it on
  the new account once it is ready and the gate admits it (`start_moved`, once). Until then `start_failures::facts` reads it as
  `Start::Moving` (`awaits_its_start`), which `holder()` maps to `Gate(Room)` (`crates/domain-model/src/ownership.rs::holder`), so
  `react()` raises no `NodeClosed` card («Relaunch or cancel»). Only while the task has no execution and the last one
  admitted is the move's source: once its node starts, the move no longer speaks for it. The deferred move is in SQLite
  (`provider_transition_steps`), so a restart reads the same.
- **`Kind::Stage`** (M-LIFE-15): the change of role of a staged task. It may change account,
  provider and model. At `Draining` it waits until the source rests with nothing pending
  (`stage_drained`: no turn, no own work, no card it waits on, no doubt, no input sent to it) and
  only then ends it; its context is the short packet `stage_packet::stage_packet` writes for the
  role, never the conversation: at `SourceFenced → ContextReady` `stage_handoff` writes the approved
  plan (`approved-plan.md`), the task's record (`task-records.md`) and, for specs a project keeps
  out of the repository, `specs/<path>` into `files/tasks/<task>/`, again identically on every
  attempt, and the packet names them; a file it cannot write aborts like any other error, never as
  a size refusal. An unknown window budgets 100,000 tokens (`UNKNOWN_WINDOW_TOKENS`); at `ContextReady` it starts its target only once the gate gives the task's
  next turn a slot (`may_take_turn`: slots and memory), else it waits there and looks again on the
  next pass. A start refused for want of an account (`WAITS_FOR_ACCOUNT`: `account_unavailable`,
  `account_signed_out`, `account_check_in_progress`, or `model_catalog_unavailable` for an account
  signed in again before its models are read) is a wait, as in `auto_launch::settle`: it gives the gate's slot back
  (`not_started`), stays at `ContextReady` with no attempt counted and no card, and tries again on
  the next pass (`stage_tests::an_implementer_without_an_account_to_start_on_waits_for_one_without_a_card`).
  Its abort records `StageHandoverFailed` and, after the third or at once when the
  start is refused for good (`REFUSED_STARTS`), raises `StageStartRefused` for the user.
  A change whose task is ending or ended (`task_ending`: its lifecycle `Finishing`, `Completed` or `Cancelled`, or
  the task with an `ending` or terminal) goes to `Aborted` at `Requested`, `Draining`, `TargetAdmitted` or
  `TargetReady`, whatever its kind, and a `Kind::Stage` one also at `SourceFenced`, `ContextReady` and right before it
  starts its target: `abort_for_ended_task` releases the context it prepared and its fence, records no
  `StageHandoverFailed` and starts no agent (the cancel already dropped the task's `handover`). A change admitted
  before its task was cancelled therefore never asks for a takeover of that task (`retake`) again: before, a move at
  `TargetAdmitted` of a cancelled task with no execution asked for one on every pass, each failure recorded a lost
  host, and that commit woke the next pass (`usage-hold.cancelled-move`). `pass` and `request_stage` request no change of role for a task another task continues
  (`live_continuation`).
- **Concurrency**: the `advancing` mutex serializes its own steps. It does **not** exclude retakes that were
  already running (F-ENGINE-12).
- **`Kind::Move` that resumes its session** (a usage limit holds the task): the plan carries `resume_session`
  (`crates/engine-sdk/src/provider_transition.rs::request_resume`, `request_resume`). At `SourceFenced → ContextReady` it prepares no handoff:
  `resumed_context` (`resumed_context`, written at `advance`) holds no context, no digest and `MOVED_ON` as the new input, and the
  target resumes the session the source ran in (`retained_handoff` returns it, `retained_handoff`; `sdk_owner.rs` `start_bound`
  continues it). Alondra requests it by itself on two events, never on a timer: each `pass` (`binding_for`) asks
  `waiting_to_go_on_elsewhere` (`TakeoverTurn`) for the tasks held by a usage limit or resumed while their account is out of
  usage, and a user's resume of such a task asks `resume_elsewhere` (`wait`, from `sdk_owner.rs` `take_if_unowned`).
  `destination` (`prepare`) moves nothing while a change is pending, the move already owns the start
  (`starts_elsewhere`) or the provider cannot resume on another account; otherwise it asks
  `account_to_go_on` (`crates/domain-model/src/provider_access.rs::account_to_go_on`) with the task as `DomainState::waiting_task` reads it
  (its pinned account and model from the selection, and `moving_on` from `options.toml`'s
  `distribution.move_when_exhausted`, read on each look like the distribution policy) and
  `accounts_file::share_sessions`.

### M-ENGINE-8 · Obligation clock (implicit, in memory)

```toml state-machine
id = "M-ENGINE-8"
code = ["crates/daemon-engine/src/obligation_watch.rs::Seen", "crates/daemon-engine/src/obligation_watch.rs::Action", "crates/daemon-engine/src/obligation_watch.rs::Overdue"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-engine/src/obligation_watch.rs::Seen` (`Seen`), with `step`, `observe` and `enforce`.
- **States per task**: `(party, owed, since, first_seen, clock, reported)`. The policy lives in
  `domain-model/src/obligation_policy.rs`.
- **Persistence and restart**: everything is lost. Deadlines count again from the first observation, which is
  safe: it only delays.
- `effective()` (`crates/domain-model/src/obligation_policy.rs`) turns `HandInput`/`HandDecision` into `Room(Gate)` when the gate says
  `waits_for_slot`.
- **Since #516** (at `68770a298`; `Seen` `crates/daemon-engine/src/obligation_watch.rs::Seen`, `Action` `Action`, `observe`
  `observe`, `enforce` `enforce`, `pass` `pass`, `apply` `apply`): the clock acts only on `HandInput` (`Requeue`) and
  `Wake`; `Action::Answer`, `settle_answers`, the `OrchestratorAnswers` port and the usage-hold aging
  (`World::orchestrator_held`, `last_pass`) are gone. `Owed::Answer` still shows in the per-task state and in the
  log line of overdue steps, but nothing acts on it.

### M-ENGINE-9 · Global usage pause (implicit, in memory, legacy)

```toml state-machine
id = "M-ENGINE-9"
code = ["crates/daemon-engine/src/usage_pause.rs::Record"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-engine/src/usage_pause.rs::Record` (`Record`).
- **States**: `exhausted`, `announced`, `resumed_at`, `strikes`, `by_margin` and `settled_cards`.
- **Waits with no time** (`Exhausted::no_session`): no account can work and no reset is known. `no_usage` says a
  signed-in subscription account is out of usage; every probe pass (`usage_probe::hold`) derives it again from the
  domain's accounts and readings, and a change of it is announced again. It only picks what the app and the notice
  say: either wait ends on the same facts.
- **Persistence and restart**: rebuilt with `usage_probe`. No `Reason::Usage` pause of the gate is created
  any more (one an older daemon left still ends once usage is clear); nodes wait on `ClaudeHeld` cards of the domain, which belong to another audit (described as M-ENGINE-28 since #540).
- **Jitter**: a pause the user did not choose resumes up to `JITTER_MAX_MS` (45 s) after its reset, at random
  (`jitter`, `usage_pause.rs`). Under `bazel test` it is half that range, so a scenario that lets the reset pass
  sees the same instants on every run. It only paces the resume; no state depends on it.

### M-ENGINE-10 · Closing a task's SDK node (implicit)

```toml state-machine
id = "M-ENGINE-10"
code = ["crates/engine-ports/src/journal.rs::TaskClosing", "crates/engine-sdk/src/task_closer.rs::due", "crates/engine-sdk/src/task_closer.rs::close_sdk_node"]
truth = ["sqlite:task_closings"]
```

- **Kind**: implicit. **Defined in**: the `TaskClosing` row (`attempts`, `next_attempt`, `rm_started_at`,
  `attempted_cleaned_at`, `since`) plus `due()` (`crates/engine-sdk/src/task_closer.rs::due`) and `close_sdk_node` (`close_sdk_node`).
- **Deadlines outside the policy**: `Timing.wait` (cleanup wait, only for a node outside the Agent SDK), `RETRY` = 5 min
  and `MAX_FAILURES` = 3, which ends in a card. An SDK node asked to clean up closes when it confirms, when the user
  ends its work after the merge, when its folder is gone or no host can start for it (M-LIFE-23), or when the turn the request started ends at rest
  (`wrap_up.cleanup_turn == Rested`, M-LIFE-10), or while a pause of Alondra's own holds the request from it
  (`cleanup_held_by_alondra`): a fact, never the wait. The node of a task ended by its merged work
  (`wrap_up.work_merged`) closes as a cancelled one's (`Due::Cancelled`): never asked to clean up or to settle
  its worktrees; their unsaved work goes to the discard card.
- **Re-checked after #505** (at `3fc0370ea`; `due()` `crates/engine-sdk/src/task_closer.rs::due`, `close_sdk_node` `close_sdk_node`, `RETRY`
  `RETRY`, `MAX_FAILURES` `MAX_FAILURES`): the states and the row are unchanged. The step "stop the host" (`close_sdk_host`,
  `close_sdk_node`, through `Owner::close` → `Owner::end`) now waits for the input or control the owner is handing to the host
  to get its receipt before the host is asked to end (M-ENGINE-5, handoff gate). Before #505 the host could close
  without reading the command, the receipt stayed uncertain, `RecordNodeEnd` was refused with `UnresolvedDispatch`
  and the close failed until a retry (counted towards `MAX_FAILURES`). The step can now last up to one handoff
  (`io_timeout`) longer; it runs inside `blocking`, so it holds no store lock. What the gate does not cover: an
  unowned host (`end_unowned_host`, `close_sdk_node`, no handoff in flight by construction) and a second live owner of the
  same node (F-ENGINE-12).
- **An unowned host taken over while it closes** (#938): the closer reads `owned` before it ends a host no owner
  holds, and a takeover (`take_over_unowned`, `take_again`) may be adopting that host meanwhile. The end of the
  unowned host (`crates/engine-sdk/src/task_closer.rs::end_unowned_host`, through
  `crates/engine-sdk/src/sdk_owner.rs::end_unless_taken_over`) now waits for the task's `TakeoverTurn`, then reads `owned_now` again. With no
  owner it ends the host as before and records `NodeEnd::Gone`; with one (`crates/engine-sdk/src/sdk_owner.rs::UnownedEnd`, `TakenOver`) it ends
  nothing and closes that owner's host in the same pass (`close_sdk_host`, `NodeEnd::Closed`). Before, both reserved
  the next owner at once: one was fenced (`StaleOwner`), the close counted a failure and waited for its retry, or the
  new host took the reservation that was to end it. The wait runs inside `blocking` and holds no store lock. A later
  takeover (`take_again`) records `TakenOver`, which the domain refuses with `CLOSING` once the task's node is closing
  (`crates/domain-model/src/checks.rs::node_closing`: terminal, node end recorded or cleanup confirmed; refused in
  `crates/domain-model/src/lifecycle.rs::record_runtime_facts`), and takes nothing. Test:
  `the_closer_ending_a_host_waits_for_a_takeover_under_way_and_closes_at_its_first_pass` (`crates/engine-sdk/src/sdk_owner/release_tests.rs`).
- **A cancel that lands during a takeover**: a takeover asked for while the task was open could start its host after
  the cancel, for the close to kill it at once and leave a crash report offered on the cancelled task. A cancelled task
  is no longer `takeable`, `record_runtime_facts` refuses its `TakenOver` with `CLOSING`, and every launch of a host
  for an execution already admitted reads the cancel again as it begins and right before the host starts
  (`crates/engine-sdk/src/sdk_owner.rs::not_cancelled`); the closer then ends the host the task had. A cancel that lands
  after that last read finds a host with an owner, which the closer closes. What follows a cancel in the journal is no
  failure (`crates/domain-model/src/crash_report.rs::task_failure`) until the task is reopened. Tests:
  `a_takeover_whose_task_is_cancelled_while_it_waits_its_turn_starts_no_host`,
  `a_takeover_whose_task_is_cancelled_after_it_reserved_its_owner_starts_no_host` and
  `an_owner_whose_task_is_cancelled_as_it_replaces_its_ended_host_starts_no_other` (`crates/engine-sdk/src/sdk_owner/session_recovery_tests.rs`).

### Timers that act on state outside `obligation_policy`

`docs/architecture/task-states.md` said that policy is "the only place a deadline may exist". Since G12 (#624) it says the
policy holds the deadlines on what a task owes and lists every timer of this table with why it is not one.

| Constant | Where | What it triggers |
|---|---|---|
| `IN_FLIGHT` 3 min | `crates/engine-admission/src/admission.rs::IN_FLIGHT` | Reserves the memory of recent admissions; frees the slot of a return, and of a start whose launch is no longer under way (F-ENGINE-1, fixed) |
| `OPENING_TIMEOUT` 120 s (was `opening_deadline` = `io_timeout_seconds`) | `crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT` at `b479c4f7c` | Replaces a host that did not open its session (overlaps the stalled-node recovery work) |
| `RELAUNCH_WAITS` | `crates/engine-sdk/src/sdk_owner.rs::RELAUNCH_WAITS` | Waits before each replacement host. How many hosts are tried is a count of facts, not a time (M-LIFE-23) |
| idle_release 2 min | `idle_release.rs` | Closes the host of an idle node (documented in admission.md) |
| `UNKNOWN_RESET_WAIT_MS` 30 min | `crates/daemon-engine/src/usage_pause.rs::UNKNOWN_RESET_WAIT_MS`, `crates/daemon-engine/src/usage_pause.rs::legacy_account_retry_ready` | An exhausted window with no reset time stops blocking |
| `TERMINATE_AFTER` | `crates/engine-admission/src/pauses.rs::TERMINATE_AFTER` | Marks done the cleanup of a pause of a node outside the Agent SDK; it signals nothing |
| `Timing.wait`, `RETRY` | `crates/engine-sdk/src/task_closer.rs::RETRY` | Forced close of a node outside the Agent SDK after the cleanup wait; an SDK node closes on the rest of its turn after the request instead (M-LIFE-10) |
| `INTERRUPT_GRACE` 10 s | `sdk_owner.rs` (`settle_interrupt`) | How long the owner waits for a host asked to interrupt its turn and stop to close, reading its interrupted result, before killing it |
| GitHub's own time to resume (`x-ratelimit-reset` from its `Date`, or `retry-after`) | `engine-ports/src/github_limit.rs` (`RateLimit::of`) | Holds the `gh` calls of the refused budget (every `gh` for a secondary limit) until the time the refusal named, and wakes the PR watcher then (M-GH-15). A time GitHub gives, not one Alondra decides |
| `UNTIMED_FIRST_WAIT` 60 s doubled up to `UNTIMED_LONGEST_WAIT` 16 min | `engine-ports/src/github_limit.rs` (`GithubPause::refused`) | Holds the `gh` calls of a limit that names no time (every `gh` for a secondary one, the refused budget's for one `gh` reports only in words), as GitHub's guidance asks (M-GH-15) |
| `HOUR` 1 h | `engine-github/src/github_calls.rs` (`run`) | Writes the hour's count of GitHub calls to the daemon log; changes no state |
| `HOUR` 1 h | `alondrad/src/memory_line.rs` (`write_hourly`) | Writes the memory of the daemon to its log; changes no state |
| `io_timeout` of one handoff (since #505) | `crates/engine-sdk/src/sdk_owner.rs::stop`, `host` at `3fc0370ea`; `crates/provider-host/src/adapter.rs::deadline` | How long a stop of an SDK owner waits for the input or control it is handing to the host before asking the host to end |

At `68770a298`: `opening_deadline` is `OPENING_TIMEOUT` = 120 s, a constant of its own (`crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT`, armed at
`dispatch` and `take_host_into`, checked at `step_once`), no longer `io_timeout_seconds` (#541). The orchestrator's `ANSWER` deadline
(10 min to remind, 20 to settle), which `obligation_policy` held and so this table never listed, was removed by #516.

At `3fc0370ea` the `sdk_owner.rs` rows above read: `opening_deadline` `dispatch`, `unopened`; `RELAUNCH_WAITS`,
`SILENT_HOSTS` `SILENT_HOSTS`; `UNOWNED_TAKE_EVERY` `crates/engine-sdk/src/sdk_owner.rs` (a cadence of retaking working tasks without an owner, removed by the stalled-node recovery work, phase 3, with `take_working_unowned`: a node whose owner ended is taken over on that end). #507 removed the idle compaction loop, which acted about two
minutes before a resting task's prompt cache expired and was not listed here (M-ENGINE-25).

Second-pass coverage A (M-ENGINE-11..17): `crates/engine-admission/src/machine_watch.rs` (code, 1-1068, and the tests
that fix the design), `crates/engine-admission/src/disk_peaks.rs`, `crates/engine-kernel-api/src/launches.rs`. Followed only as far as needed to check guards:
`engine-admission/src/admission.rs` (`admit`, `snapshot_locked`, `working_tasks`, `reserving_tasks`,
`hold_for_disk`), `engine-ports/src/disk.rs`, `system/src/disk.rs`, `engine-ports/src/machine.rs`, `engine-admission/src/swap_disk.rs`,
`engine-sdk/src/sdk_owner.rs` (`start_bound`), `domain-rules/src/rules/run_rules.rs` (`AdmitExecution`, `RecordTaskWorktree`),
`engine-kernel/src/domain_runtime.rs` (`set_task_worktree`, `changed`), `engine-worktrees/src/ended_worktrees.rs`,
`daemon-server/src/domain_bootstrap.rs` (`agent_waiting_machine`), `alondrad/src/{lib,assemble}.rs`. Not audited:
`machine_state.rs` (`MacState`, memory and swap) beyond its use. The `git log` of the four main files shows only crate
and port moves (#298, #300, #363, #366, #406, #434, #445, #447, #478, #496), with no earlier fix for what follows.

```toml timers
[[timer]]
name = "SLOW"
where = "crates/daemon-server/src/views/screen_times.rs"
decides = "pace"
triggers = "a screen that took this long leaves a line in the log with what it waited for; no state depends on it"
[[timer]]
name = "SERIES"
where = "crates/engine-github/src/domain_verdicts.rs"
decides = "pace"
triggers = "how long after each answer GitHub is asked again while it works out whether pull requests merge; the state follows GitHub's answer, never the wait"
[[timer]]
name = "OWED_AFTER_LIMIT"
where = "crates/engine-ports/src/github_limit.rs"
decides = "pace"
triggers = "how long after a GitHub limit ends the background reads wait for the call the limit refused the user; no state depends on it"
[[timer]]
name = "CHECK_EVERY"
where = "crates/core/src/program_updates.rs"
decides = "pace"
[[timer]]
name = "AUTOMATIC_AFTER_MS"
where = "crates/core/src/program_updates.rs"
decides = "state"
machine = "M-SERVER-D14"
triggers = "with the automatic mode on, an update to a version this Mac first saw this long ago is queued (M-SERVER-D14)"
[[timer]]
name = "UPDATE_TIMEOUT"
where = "crates/host/src/program_update.rs"
decides = "state"
machine = "M-SERVER-D14"
triggers = "an updater that has not ended is ended and the update recorded as timed out (M-SERVER-D14)"
[[timer]]
name = "VERSION_TIMEOUT"
where = "crates/host/src/program_update.rs"
decides = "state"
machine = "M-SERVER-D14"
triggers = "a program that does not say its version within this time is recorded as not answering (M-SERVER-D14)"
[[timer]]
name = "PROCESSES_TIMEOUT"
where = "crates/host/src/program_update.rs"
decides = "state"
machine = "M-SERVER-D14"
triggers = "a list of processes that does not come leaves the program taken as used by another window, so it is not replaced (M-SERVER-D14)"
[[timer]]
name = "FETCH_TIMEOUT"
where = "crates/daemon-server/src/program_updates.rs"
decides = "pace"
[[timer]]
name = "LOOK_EVERY"
where = "crates/daemon-server/src/program_updates.rs"
decides = "pace"
[[timer]]
name = "UPDATER_LOOK_EVERY"
where = "crates/daemon-server/src/program_updates.rs"
decides = "pace"
[[timer]]
name = "RECHECK_WHILE_UPDATED"
where = "crates/daemon-server/src/claude_check.rs"
decides = "pace"
[[timer]]
name = "ANTIGRAVITY_UNKNOWN_RESET_RETRY"
where = "crates/daemon-engine/src/provider_access.rs"
decides = "state"
machine = "M-ENGINE-28"
triggers = "a task a Gemini Enterprise account of Antigravity held for usage with no reset time (a turn without usage whose session log names no used-up quota) tries again this long after the refusal (M-ENGINE-28)"
[[timer]]
name = "LIMIT"
where = "crates/system/src/edit_notices.rs"
decides = "pace"
[[timer]]
name = "LIMIT"
where = "crates/system/src/clashes.rs"
decides = "pace"
[[timer]]
name = "BRANCH_REMOTE_LIMIT"
where = "crates/system/src/launch_worktree.rs"
decides = "state"
machine = "M-ENGINE-7"
triggers = "a remote that does not answer, within this limit, whether it has the branch of a task whose folder was deleted (git ls-remote), or that does not send it (git fetch), leaves the branch unknown and counts as one more host that failed (M-ENGINE-7, M-LIFE-23)"
[[timer]]
name = "CUT_WINDOW"
where = "crates/domain-model/src/lifecycle/native_cut.rs"
decides = "state"
machine = "M-LIFE-24"
triggers = "the window in which a task's turns Codex cut without saying why count towards the 2 Alondra sends on before asking the user (M-LIFE-24)"
[[timer]]
name = "FIRST_WAIT"
where = "crates/domain-model/src/lifecycle/native_cut.rs"
decides = "state"
machine = "M-LIFE-24"
triggers = "the wait before the first try of a turn Codex gave up on for a failure that passes, doubled on each one in a row (M-LIFE-24)"
[[timer]]
name = "LONGEST_WAIT"
where = "crates/domain-model/src/lifecycle/native_cut.rs"
decides = "state"
machine = "M-LIFE-24"
triggers = "the longest wait before another try of a turn Codex gave up on for a failure that passes (M-LIFE-24)"
[[timer]]
name = "UNTIMED_FIRST_WAIT"
where = "crates/engine-ports/src/github_limit.rs"
decides = "state"
machine = "M-GH-15"
triggers = "how long the gh calls of a hold (every call for a secondary limit, one budget for a limit only in gh's words) wait after a GitHub rate limit that names no time, doubled while it repeats (M-GH-15)"
[[timer]]
name = "UNTIMED_LONGEST_WAIT"
where = "crates/engine-ports/src/github_limit.rs"
decides = "state"
machine = "M-GH-15"
triggers = "the longest hold after repeated GitHub rate limits that name no time (M-GH-15)"
[[timer]]
name = "DEFAULT_MINUTES"
where = "crates/domain-model/src/command_runs.rs"
decides = "state"
machine = "M-CARDS-11"
triggers = "the time limit of a command a node hands over without one: Alondra stops it then and reports it stopped at its limit (M-CARDS-11)"
[[timer]]
name = "MOST_MINUTES"
where = "crates/domain-model/src/command_runs.rs"
decides = "state"
machine = "M-CARDS-11"
triggers = "the longest time limit a node may give a command it hands over; a longer one is refused (M-CARDS-11)"
[[timer]]
name = "SPEC_RUN_MINUTES"
where = "crates/domain-rules/src/rules/command_run_rules.rs"
decides = "state"
machine = "M-CARDS-11"
triggers = "the time limit of the run of the suites a node asks for with spec_run: Alondra stops it then and reports it stopped at its limit (M-CARDS-11)"
[[timer]]
name = "DEFAULT_POLL_INTERVAL"
where = "crates/engine-ports/src/github_reads.rs"
decides = "pace"
triggers = "how long the daemon waits before asking GitHub again whether a repository changed, when GitHub names no X-Poll-Interval; a change is read when it arrives, so no state depends on the wait"
[[timer]]
name = "HOUR"
where = "crates/engine-github/src/github_calls.rs"
decides = "pace"
triggers = "how often the daemon log gets the count of GitHub calls; no state depends on it"
[[timer]]
name = "HOUR"
where = "crates/alondrad/src/memory_line.rs"
decides = "pace"
triggers = "how often the daemon log gets the memory of the daemon; no state depends on it"
[[timer]]
name = "LOOK_AT_THE_CLOCK_EVERY"
where = "crates/agent-runtime/src/owned_host.rs"
decides = "pace"
triggers = "how often an opening host's exit and the daemon's clock are looked at; the I/O timeout decides"
[[timer]]
name = "GAUGE_SAMPLE_LATE_MS"
where = "crates/daemon-server/src/views/live.rs"
decides = "pace"
triggers = "a view that reads the home gauges from a sample older than this shows them but does not keep them for the minute the views cache them; no state depends on it"
[[timer]]
name = "NO_CHECKS_GRACE"
where = "crates/core/src/automerge.rs"
decides = "state"
machine = "M-GH-3"
triggers = "a PR with no checks listed becomes mergeable once the grace ends"
[[timer]]
name = "STATUS_TIMEOUT"
where = "crates/core/src/claude_account.rs"
decides = "pace"
[[timer]]
name = "DEFAULT_CLOSE_FREE_NODES_AFTER"
where = "crates/core/src/config.rs"
decides = "state"
machine = "M-LIFE-10"
triggers = "closes a free node after it has been idle this long"
[[timer]]
name = "LAUNCH_TIMEOUT"
where = "crates/core/src/lib.rs"
decides = "pace"
[[timer]]
name = "LAUNCH_WINDOW"
where = "crates/core/src/tasks/derive.rs"
decides = "pace"
[[timer]]
name = "FIRST_RETRY_AFTER_MS"
where = "crates/core/src/update.rs"
decides = "pace"
[[timer]]
name = "SAME_WEEK_MILLIS"
where = "crates/core/src/usage.rs"
decides = "pace"
[[timer]]
name = "KEEP_DAYS"
where = "crates/engine-admission/src/machine_state.rs"
decides = "pace"
[[timer]]
name = "ROOM_WINDOW"
where = "crates/engine-admission/src/machine_state.rs"
decides = "pace"
[[timer]]
name = "WARNING_SPACING"
where = "crates/engine-admission/src/machine_state.rs"
decides = "pace"
[[timer]]
name = "KILL_AFTER"
where = "crates/engine-admission/src/runaway.rs"
decides = "pace"
[[timer]]
name = "NOTING_ONLY"
where = "crates/engine-admission/src/runaway.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/engine-admission/src/load_log.rs"
decides = "pace"
[[timer]]
name = "KEEP_DAYS"
where = "crates/engine-admission/src/load_log.rs"
decides = "pace"
[[timer]]
name = "HORIZON"
where = "crates/engine-admission/src/swap_disk.rs"
decides = "pace"
[[timer]]
name = "MAX_GAP"
where = "crates/engine-admission/src/swap_disk.rs"
decides = "pace"
[[timer]]
name = "WINDOW"
where = "crates/engine-admission/src/swap_disk.rs"
decides = "pace"
[[timer]]
name = "FRESH_MS"
where = "crates/engine-ports/src/issues.rs"
decides = "pace"
[[timer]]
name = "CHECK_EVERY"
where = "crates/daemon-engine/src/accounts.rs"
decides = "pace"
[[timer]]
name = "DAY"
where = "crates/daemon-engine/src/antigravity_accounts.rs"
decides = "pace"
[[timer]]
name = "HOUR"
where = "crates/daemon-engine/src/antigravity_accounts.rs"
decides = "pace"
[[timer]]
name = "STOPPED_FOR_MS"
where = "crates/daemon-engine/src/cleanup.rs"
decides = "state"
machine = "M-LIFE-10"
triggers = "a node whose session stopped a day ago with no task is cleaned up"
[[timer]]
name = "STOP_WAIT"
where = "crates/daemon-engine/src/cleanup.rs"
decides = "pace"
[[timer]]
name = "GRACE"
where = "crates/daemon-engine/src/local_network_card.rs"
decides = "state"
machine = "M-ENGINE-22"
triggers = "raises the local network card once access stays denied this long"
[[timer]]
name = "TICK"
where = "crates/daemon-engine/src/local_network_card.rs"
decides = "pace"
[[timer]]
name = "PASS"
where = "crates/daemon-engine/src/obligation_watch.rs"
decides = "pace"
[[timer]]
name = "SUMMARY_EVERY"
where = "crates/daemon-engine/src/obligation_watch.rs"
decides = "pace"
[[timer]]
name = "ONE_RUN"
where = "crates/daemon-engine/src/report_held_card.rs"
decides = "pace"
[[timer]]
name = "TICK"
where = "crates/daemon-engine/src/report_held_card.rs"
decides = "pace"
[[timer]]
name = "BACKOFF_BASE_MS"
where = "crates/daemon-engine/src/usage_pause.rs"
decides = "state"
machine = "M-ENGINE-9"
triggers = "sets when a pause after a flapping return lifts"
[[timer]]
name = "BACKOFF_CAP_MS"
where = "crates/daemon-engine/src/usage_pause.rs"
decides = "state"
machine = "M-ENGINE-9"
triggers = "caps when a pause after a flapping return lifts"
[[timer]]
name = "FLAP_WINDOW_MS"
where = "crates/daemon-engine/src/usage_pause.rs"
decides = "state"
machine = "M-ENGINE-9"
triggers = "a return inside it counts as a strike and lengthens the pause"
[[timer]]
name = "JITTER_MAX_MS"
where = "crates/daemon-engine/src/usage_pause.rs"
decides = "pace"
[[timer]]
name = "UNKNOWN_RESET_WAIT_MS"
where = "crates/daemon-engine/src/usage_pause.rs"
decides = "state"
machine = "M-ENGINE-9"
triggers = "an exhausted window with no reset time stops blocking"
[[timer]]
name = "RETAKE_PAUSE_MS"
where = "crates/engine-sdk/src/provider_transition.rs"
decides = "pace"
triggers = "10 s that an admitted change of session waits after asking a host to take over its execution before it asks again, so that a host that cannot start (its failure wakes the next look at the changes at once) is not launched back to back"
[[timer]]
name = "EVERY"
where = "crates/daemon-engine/src/usage_probe.rs"
decides = "pace"
[[timer]]
name = "TIMEOUT"
where = "crates/daemon-engine/src/usage_probe.rs"
decides = "pace"
[[timer]]
name = "DORMANT"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "pace"
[[timer]]
name = "GRACE"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "state"
machine = "M-SERVER-R6"
triggers = "ends the Live Activity once everything has been at zero this long"
[[timer]]
name = "GROWTH_SETTLE"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "pace"
[[timer]]
name = "MAX_BACKOFF"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "pace"
[[timer]]
name = "REPEAT"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "pace"
[[timer]]
name = "SETTLE"
where = "crates/daemon-server/src/activity_push/schedule.rs"
decides = "pace"
[[timer]]
name = "RECHECK_EVERY"
where = "crates/daemon-server/src/claude_check.rs"
decides = "pace"
[[timer]]
name = "RETRY_UPDATE_AFTER"
where = "crates/daemon-server/src/claude_check.rs"
decides = "pace"
[[timer]]
name = "DETAILS_INTERVAL"
where = "crates/engine-ports/src/github.rs"
decides = "pace"
[[timer]]
name = "PR_POLL"
where = "crates/engine-ports/src/github.rs"
decides = "pace"
[[timer]]
name = "CLEAN_CACHE_MILLIS"
where = "crates/daemon-server/src/client_routes/pr_details.rs"
decides = "pace"
[[timer]]
name = "HEAD_PAUSE"
where = "crates/daemon-server/src/client_routes/pr_details.rs"
decides = "pace"
[[timer]]
name = "PRESENT_PAUSE"
where = "crates/daemon-server/src/client_routes/pr_details.rs"
decides = "pace"
[[timer]]
name = "LOCAL_LIMIT"
where = "crates/system/src/branch_refresh.rs"
decides = "pace"
[[timer]]
name = "NETWORK_LIMIT"
where = "crates/system/src/branch_refresh.rs"
decides = "pace"
[[timer]]
name = "LEDGER_FETCH_LIMIT"
where = "crates/system/src/probata_reading.rs"
decides = "pace"
[[timer]]
name = "GREP_LIMIT"
where = "crates/system/src/probata_changes.rs"
decides = "pace"
triggers = "how long git may take to look for a mark in a commit before the read of its changes fails; no state depends on it"
[[timer]]
name = "GIT_LIMIT"
where = "crates/system/src/probata_merge.rs"
decides = "pace"
triggers = "how long git may take to register or remove the empty folder a merge is read in before that read fails; no state depends on it"
[[timer]]
name = "BUILD"
where = "crates/daemon-server/src/client_routes/reports.rs"
decides = "pace"
[[timer]]
name = "SEND"
where = "crates/daemon-server/src/client_routes/reports.rs"
decides = "pace"
[[timer]]
name = "KEPT"
where = "crates/daemon-server/src/delivery_review.rs"
decides = "pace"
[[timer]]
name = "FLUSH_EVERY"
where = "crates/daemon-server/src/device_expiry.rs"
decides = "pace"
[[timer]]
name = "IN_USE_MS"
where = "crates/daemon-server/src/device_expiry.rs"
decides = "state"
machine = "M-SERVER-D1"
triggers = "a device used within this span is not expired"
[[timer]]
name = "RELAY_FORGOT_SPAN_MS"
where = "crates/daemon-server/src/device_expiry.rs"
decides = "state"
machine = "M-SERVER-D1"
triggers = "a device the relay keeps forgetting for this long is expired"
[[timer]]
name = "CHECK"
where = "crates/daemon-server/src/direct/bonjour.rs"
decides = "pace"
[[timer]]
name = "RETRY"
where = "crates/daemon-server/src/direct/bonjour.rs"
decides = "pace"
[[timer]]
name = "APPROVAL_TTL_MS"
where = "crates/daemon-server/src/direct/pairing.rs"
decides = "state"
machine = "M-SERVER-D3"
triggers = "an approval not collected in time expires"
[[timer]]
name = "DECIDED_TTL_MS"
where = "crates/daemon-server/src/direct/pairing.rs"
decides = "state"
machine = "M-SERVER-D3"
triggers = "a decided pairing request is forgotten"
[[timer]]
name = "PENDING_TTL_MS"
where = "crates/daemon-server/src/direct/pairing.rs"
decides = "state"
machine = "M-SERVER-D3"
triggers = "a pairing request not decided in time expires"
[[timer]]
name = "START_WINDOW_MS"
where = "crates/daemon-server/src/direct/pairing.rs"
decides = "pace"
[[timer]]
name = "AT_DESK_FOR_MS"
where = "crates/daemon-server/src/domain_delivery.rs"
decides = "pace"
[[timer]]
name = "PUSH_LIFETIME"
where = "crates/daemon-server/src/domain_delivery.rs"
decides = "state"
machine = "M-STORE-1"
triggers = "a push the relay keeps answering `apns_retry_later` to is discarded when its next retry would fall past this lifetime (M-STORE-1)"
[[timer]]
name = "RETRY_BACKOFF"
where = "crates/daemon-server/src/domain_delivery.rs"
decides = "pace"
[[timer]]
name = "HELLO_TIMEOUT"
where = "crates/daemon-server/src/iroh_admission.rs"
decides = "pace"
[[timer]]
name = "RETRY"
where = "crates/daemon-server/src/iroh_endpoint.rs"
decides = "pace"
[[timer]]
name = "SEND_PAUSE"
where = "crates/daemon-server/src/push_gate.rs"
decides = "pace"
[[timer]]
name = "UNKNOWN_MERGE_PATIENCE"
where = "crates/daemon-server/src/push_gate.rs"
decides = "pace"
[[timer]]
name = "MIN_INTERVAL"
where = "crates/daemon-server/src/push_retract.rs"
decides = "pace"
[[timer]]
name = "SETTLE"
where = "crates/daemon-server/src/push_retract.rs"
decides = "pace"
[[timer]]
name = "PROBE_EVERY"
where = "crates/daemon-server/src/reachability.rs"
decides = "pace"
[[timer]]
name = "PROBE_TIMEOUT"
where = "crates/daemon-server/src/reachability.rs"
decides = "pace"
[[timer]]
name = "REFRESH"
where = "crates/daemon-server/src/reachability.rs"
decides = "pace"
[[timer]]
name = "HEARTBEAT"
where = "crates/daemon-server/src/service/relay.rs"
decides = "pace"
[[timer]]
name = "IROH_BIND_RETRY"
where = "crates/daemon-server/src/service/relay.rs"
decides = "pace"
[[timer]]
name = "RETRY"
where = "crates/daemon-server/src/service/relay.rs"
decides = "pace"
[[timer]]
name = "STALE_READING_MS"
where = "crates/daemon-server/src/views/usage_gauge.rs"
decides = "pace"
[[timer]]
name = "MAX_SKEW_MS"
where = "crates/daemon-server/src/auth.rs"
decides = "pace"
[[timer]]
name = "PAIRING_TTL"
where = "crates/daemon-server/src/auth.rs"
decides = "state"
machine = "M-SERVER-D4"
triggers = "a local pairing code expires"
[[timer]]
name = "EXPIRED_KEPT_MS"
where = "crates/daemon-server/src/device_usage.rs"
decides = "state"
machine = "M-SERVER-D1"
triggers = "the record of an expired device is forgotten"
[[timer]]
name = "RESULTS_KEPT_FOR"
where = "crates/engine-ports/src/files_retention.rs"
decides = "state"
machine = "M-GH-13"
triggers = "deletes a saved result after its task closed"
[[timer]]
name = "STORED_KEPT_FOR"
where = "crates/engine-ports/src/files_retention.rs"
decides = "state"
machine = "M-GH-13"
triggers = "deletes stored card files after the card and task ended"
[[timer]]
name = "LIMIT"
where = "crates/engine-github/src/branch_refresh_flow.rs"
decides = "pace"
[[timer]]
name = "AFTER_START"
where = "crates/engine-ports/src/local_network.rs"
decides = "pace"
[[timer]]
name = "FRESH"
where = "crates/engine-ports/src/local_network.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/daemon-support/src/node_cost.rs"
decides = "pace"
[[timer]]
name = "WINDOW"
where = "crates/daemon-support/src/node_cost.rs"
decides = "pace"
[[timer]]
name = "JWT_LIFETIME_MS"
where = "crates/daemon-server/src/push.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/daemon-server/src/relaunch.rs"
decides = "pace"
[[timer]]
name = "PREFLIGHT_TIMEOUT"
where = "crates/daemon-server/src/relaunch.rs"
decides = "pace"
[[timer]]
name = "RETRY_REJECTED"
where = "crates/daemon-server/src/relaunch.rs"
decides = "pace"
[[timer]]
name = "VERSION_TIMEOUT"
where = "crates/daemon-server/src/relaunch.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/engine-ports/src/reports.rs"
decides = "pace"
[[timer]]
name = "ONE_TRY"
where = "crates/engine-ports/src/reports.rs"
decides = "pace"
[[timer]]
name = "TTL"
where = "crates/daemon-server/src/service_files.rs"
decides = "pace"
[[timer]]
name = "TTL"
where = "crates/engine-ports/src/stored_files.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/daemon-server/src/updates.rs"
decides = "pace"
[[timer]]
name = "FETCH_TIMEOUT"
where = "crates/daemon-server/src/updates.rs"
decides = "pace"
[[timer]]
name = "UPGRADE_TIMEOUT"
where = "crates/daemon-server/src/updates.rs"
decides = "pace"
[[timer]]
name = "API_RETRIES"
where = "crates/domain-model/src/api_failure.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "sends a node back by itself after an API error once the wait ends"
[[timer]]
name = "FRESH_TURN"
where = "crates/domain-model/src/api_failure.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "a node that answered this long after an API error fails anew, not again"
[[timer]]
name = "OUTAGE_PROBE"
where = "crates/domain-model/src/api_failure.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "one node is sent back to probe a down API"
[[timer]]
name = "QUIET_RETRY"
where = "crates/domain-model/src/api_failure.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "a node past its retries is sent back without a card"
[[timer]]
name = "HAND_INPUT"
where = "crates/domain-model/src/obligation_policy.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "gives up a node's process holding a handed input as hung"
[[timer]]
name = "STRIKE_GAP"
where = "crates/domain-model/src/pr_identity.rs"
decides = "pace"
[[timer]]
name = "HOLD_LOG_EVERY"
where = "crates/engine-admission/src/admission.rs"
decides = "pace"
[[timer]]
name = "IN_FLIGHT"
where = "crates/engine-admission/src/admission.rs"
decides = "state"
machine = "M-ENGINE-1"
triggers = "frees the slot of an admitted start after it"
[[timer]]
name = "SPACING"
where = "crates/engine-admission/src/admission.rs"
decides = "pace"
[[timer]]
name = "TICK"
where = "crates/engine-admission/src/admission.rs"
decides = "pace"
[[timer]]
name = "TICK"
where = "crates/engine-admission/src/machine_watch.rs"
decides = "pace"
[[timer]]
name = "TERMINATE_AFTER"
where = "crates/engine-admission/src/pauses.rs"
decides = "state"
machine = "M-ENGINE-2"
triggers = "marks done the cleanup of a pause of a node outside the Agent SDK"
[[timer]]
name = "FIRST_BACKOFF"
where = "crates/engine-github/src/domain_merges.rs"
decides = "pace"
[[timer]]
name = "FIRST_MERGE_RETRY"
where = "crates/engine-github/src/domain_merges.rs"
decides = "pace"
[[timer]]
name = "LAST_BACKOFF"
where = "crates/engine-github/src/domain_merges.rs"
decides = "pace"
[[timer]]
name = "SERIES"
where = "crates/engine-github/src/domain_verdicts.rs"
decides = "pace"
triggers = "how long after each answer GitHub is asked again while it works out whether pull requests merge; the verdict is GitHub's answer, so no state depends on the wait"
[[timer]]
name = "OWED_AFTER_LIMIT"
where = "crates/engine-ports/src/github_limit.rs"
decides = "pace"
triggers = "how long after a GitHub limit ends the background calls let the call it refused the user go first; no state depends on it"
[[timer]]
name = "FIRST_SWEEP"
where = "crates/engine-github/src/open_pr_sweep.rs"
decides = "pace"
[[timer]]
name = "SWEEP_INTERVAL"
where = "crates/engine-github/src/open_pr_sweep.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/engine-kernel/src/retention.rs"
decides = "pace"
[[timer]]
name = "FIRST_AFTER"
where = "crates/engine-kernel/src/retention.rs"
decides = "pace"
[[timer]]
name = "VERSION_TIMEOUT"
where = "crates/engine-kernel-api/src/sdk_backend.rs"
decides = "pace"
[[timer]]
name = "KEPT_MS"
where = "crates/engine-live/src/contexts.rs"
decides = "pace"
[[timer]]
name = "DEADLINE"
where = "crates/engine-mcp/src/mcp_probe.rs"
decides = "pace"
[[timer]]
name = "DEADLINE"
where = "crates/engine-mcp/src/mcp_remove.rs"
decides = "pace"
[[timer]]
name = "ANSWER"
where = "crates/engine-mcp/src/mcp_waits.rs"
decides = "pace"
[[timer]]
name = "ANSWER_UNDER_TEST"
where = "crates/engine-mcp/src/mcp_waits.rs"
decides = "pace"
[[timer]]
name = "APPS_GIVE_UP"
where = "crates/engine-mcp/src/mcp_waits.rs"
decides = "pace"
[[timer]]
name = "LISTENER"
where = "crates/engine-mcp/src/mcp_waits.rs"
decides = "pace"
[[timer]]
name = "SIGN_IN_CACHE"
where = "crates/engine-mcp/src/mcp_waits.rs"
decides = "pace"
[[timer]]
name = "OPENING"
where = "crates/engine-ports/src/mcp.rs"
decides = "state"
machine = "M-ENGINE-4"
triggers = "a sign-in Claude was asked to open and has not answered stops counting as being opened: the node's host may be released and the next Connect asks Claude again"
[[timer]]
name = "SWEEP_PAUSE"
where = "crates/engine-orchestrator/src/domain_orchestrator.rs"
decides = "pace"
[[timer]]
name = "CLAUDE_CACHE_MS"
where = "crates/engine-orchestrator/src/orchestrator_conversation.rs"
decides = "state"
machine = "M-ORCH-1"
triggers = "once the prompt cache lapsed, the orchestrator's next batch starts a new conversation instead of resuming"
[[timer]]
name = "STALLED_AFTER"
where = "crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs"
decides = "state"
machine = "M-ORCH-1"
triggers = "declares the orchestrator stalled when its pending work made no progress"
[[timer]]
name = "WAKE"
where = "crates/engine-orchestrator/src/orchestrator_codex.rs"
decides = "pace"
[[timer]]
name = "WAKE"
where = "crates/engine-orchestrator/src/orchestrator_sdk.rs"
decides = "pace"
[[timer]]
name = "OUTAGE_WINDOW"
where = "crates/engine-ports/src/api.rs"
decides = "state"
machine = "M-LIFE-5"
triggers = "several failures inside it mean the API is down; outside it the health reads unknown"
[[timer]]
name = "ORCHESTRATOR_MESSAGE_TTL_MS"
where = "crates/engine-ports/src/journal.rs"
decides = "state"
machine = "M-ORCH-2"
triggers = "a message to the orchestrator older than this is dropped"
[[timer]]
name = "CHECK_LIMIT"
where = "crates/engine-ports/src/worktrees.rs"
decides = "pace"
[[timer]]
name = "EVERY"
where = "crates/engine-sdk/src/account_move.rs"
decides = "pace"
[[timer]]
name = "NO_RESET"
where = "crates/engine-sdk/src/account_move.rs"
decides = "state"
machine = "M-ENGINE-6"
triggers = "a task moved by a limit with no reset time stays on its account this long"
[[timer]]
name = "FIRST_BACKOFF"
where = "crates/engine-sdk/src/auto_launch.rs"
decides = "pace"
[[timer]]
name = "LAST_BACKOFF"
where = "crates/engine-sdk/src/auto_launch.rs"
decides = "pace"
[[timer]]
name = "TICK"
where = "crates/engine-sdk/src/auto_launch.rs"
decides = "pace"
[[timer]]
name = "LISTENER_LOOK"
where = "crates/engine-sdk/src/idle_release.rs"
decides = "pace"
[[timer]]
name = "SIGN_IN_HOLD"
where = "crates/engine-sdk/src/idle_release.rs"
decides = "state"
machine = "M-ENGINE-4"
triggers = "the host of a resting node kept open for a sign-in listener may be released"
[[timer]]
name = "LOOK_SPACING"
where = "crates/engine-sdk/src/idle_release.rs"
decides = "pace"
[[timer]]
name = "HALT_GRACE"
where = "crates/engine-sdk/src/sdk_owner.rs"
decides = "pace"
[[timer]]
name = "INTERRUPT_GRACE"
where = "crates/engine-sdk/src/sdk_owner.rs"
decides = "state"
machine = "M-ENGINE-4"
triggers = "kills a host that stayed open after it was asked to interrupt its turn and stop"
[[timer]]
name = "OPENING_TIMEOUT"
where = "crates/engine-sdk/src/sdk_owner.rs"
decides = "state"
machine = "M-ENGINE-4"
triggers = "replaces a host that did not open its native session"
[[timer]]
name = "RELAUNCH_WAITS"
where = "crates/engine-sdk/src/sdk_owner.rs"
decides = "state"
machine = "M-ENGINE-4"
triggers = "a new host is launched only after the wait for its failure count"
[[timer]]
name = "WAKE"
where = "crates/engine-sdk/src/sdk_owner.rs"
decides = "pace"
triggers = "the owner looks again on its own; what the store issues for it rings its bell sooner"
[[timer]]
name = "FIVE_MINUTES_MS"
where = "crates/engine-sdk/src/sdk_owner/session_refresh.rs"
decides = "state"
machine = "M-ENGINE-25"
triggers = "a task whose prompt cache lapsed starts a new session"
[[timer]]
name = "HOUR_MS"
where = "crates/engine-sdk/src/sdk_owner/session_refresh.rs"
decides = "state"
machine = "M-ENGINE-25"
triggers = "a task whose prompt cache lapsed starts a new session"
[[timer]]
name = "FIRST_BACKOFF"
where = "crates/engine-sdk/src/task_closer.rs"
decides = "pace"
[[timer]]
name = "LAST_BACKOFF"
where = "crates/engine-sdk/src/task_closer.rs"
decides = "pace"
[[timer]]
name = "RETRY"
where = "crates/engine-sdk/src/task_closer.rs"
decides = "pace"
[[timer]]
name = "TICK"
where = "crates/engine-sdk/src/task_closer.rs"
decides = "pace"
[[timer]]
name = "UPDATE_TIMEOUT"
where = "crates/host/src/claude_update.rs"
decides = "pace"
[[timer]]
name = "VERSION_TIMEOUT"
where = "crates/host/src/claude_update.rs"
decides = "pace"
[[timer]]
name = "FIRST_WAIT"
where = "crates/host/src/startup.rs"
decides = "pace"
[[timer]]
name = "LONGEST_WAIT"
where = "crates/host/src/startup.rs"
decides = "pace"
[[timer]]
name = "WINDOW_MILLIS"
where = "crates/host/src/startup.rs"
decides = "pace"
[[timer]]
name = "FIVE_MINUTES"
where = "crates/provider-claude/src/context.rs"
decides = "pace"
[[timer]]
name = "HOUR"
where = "crates/provider-claude/src/context.rs"
decides = "pace"
[[timer]]
name = "SAMPLES_MS"
where = "crates/store-sqlite/src/metrics_fold.rs"
decides = "state"
machine = "M-STORE-13"
triggers = "folds and deletes the samples of an ended task"
[[timer]]
name = "TASKS_MS"
where = "crates/store-sqlite/src/metrics_fold.rs"
decides = "state"
machine = "M-STORE-13"
triggers = "adds an ended task's row into its week and deletes it"
[[timer]]
name = "FRESH"
where = "crates/store-sqlite/src/owner.rs"
decides = "pace"
[[timer]]
name = "RECOVERY_WINDOW"
where = "crates/store-sqlite/src/recovery_copies.rs"
decides = "state"
machine = "M-STORE-9"
triggers = "deletes the old database kept as recovery copy"
[[timer]]
name = "WINDOW_MS"
where = "crates/store-sqlite/src/retention.rs"
decides = "state"
machine = "M-STORE-13"
triggers = "deletes journal rows older than the window, and the saved tool outputs of a task that last ended before it"
[[timer]]
name = "FIRST_PERIOD_MS"
where = "crates/store-sqlite/src/finished_work/window.rs"
decides = "pace"
triggers = "how far back the first review of a schedule looks for setbacks; no state depends on it"
[[timer]]
name = "SUMMARY_AFTER_MS"
where = "crates/store-sqlite/src/history_summary.rs"
decides = "state"
machine = "M-LIFE-20"
triggers = "replaces the journal events of a task that last ended this long ago with its summary"
[[timer]]
name = "LOCK_ABANDONED"
where = "crates/system/src/claude_trust.rs"
decides = "pace"
[[timer]]
name = "LOCK_WAIT"
where = "crates/system/src/claude_trust.rs"
decides = "pace"
[[timer]]
name = "PROBE_TIMEOUT"
where = "crates/system/src/codex_account.rs"
decides = "pace"
[[timer]]
name = "PROBE_TIMEOUT"
where = "crates/system/src/antigravity_account.rs"
decides = "pace"
[[timer]]
name = "VERSION_TIMEOUT"
where = "crates/system/src/antigravity_account.rs"
decides = "pace"
[[timer]]
name = "EXCHANGE"
where = "crates/system/src/sign_in_returns.rs"
decides = "pace"
[[timer]]
name = "LIMIT"
where = "crates/system/src/ledger_driver.rs"
decides = "pace"
triggers = "how long the read of the ledger merge driver and its registration may take before the task starts without it; no state depends on it"
[[timer]]
name = "SAMPLE_AFTER"
where = "crates/daemon-support/src/silent_work.rs"
decides = "pace"
triggers = "after 60 seconds without observed progress, permits a one-second process sample"
[[timer]]
name = "PRIVACY_AFTER"
where = "crates/daemon-support/src/silent_work.rs"
decides = "state"
machine = "M-ENGINE-31"
triggers = "after five minutes, two dominant filesystem samples may stop the matching CLI host"
[[timer]]
name = "BACKGROUND_AFTER"
where = "crates/daemon-support/src/silent_work.rs"
decides = "state"
machine = "M-ENGINE-31"
triggers = "after thirty minutes without output and with less than two CPU seconds, sends one job warning"
[[timer]]
name = "EVERY"
where = "crates/daemon-server/src/model_data.rs"
decides = "pace"
[[timer]]
name = "FETCH_TIMEOUT"
where = "crates/daemon-server/src/model_data.rs"
decides = "pace"
[[timer]]
name = "PRICES_EVERY_MS"
where = "crates/daemon-server/src/model_data.rs"
decides = "pace"
```

### M-ENGINE-33 · Turn permit (`TurnPermit`)

```toml state-machine
id = "M-ENGINE-33"
code = ["crates/engine-admission/src/turn_permit.rs::TurnPermit", "crates/engine-ports/src/hosts.rs::ExecutionHold"]
truth = ["memory"]
```

- **Kind**: explicit, per task, in memory. A restart starts with none.
- **States**: `Waiting`, and `Carried { by: Owner | Takeover }`. There is no permit without a carrier.

| From | Event [guard] | To |
|---|---|---|
| Waiting | the gate lets the turn go on [nothing holds the execution] | Carried |
| Waiting | the gate lets the turn go on [held] | Waiting |
| Carried | the carrier ends without handing the input (`owner_ended`) | Waiting |
| Carried | the node reads the input, or the turn is withdrawn (the task ends or stops waiting) | Waiting (no entry) |

- **Holds** (`ExecutionHold`, closed list, each with what ends it): a move of the worktree, a change of session, a change
  of account, a card that asks the user, not enough disk, Alondra still starting, nothing for a host to take. A task
  that has a host, or whose node goes on, is never held.

### M-ENGINE-11 · Machine incident (explicit: `Option<Incident>` + `step_with_disk_measurement`)

```toml state-machine
id = "M-ENGINE-11"
code = ["crates/engine-admission/src/machine_watch.rs::Incident", "crates/engine-admission/src/machine_watch.rs::step_with_disk_measurement", "crates/engine-admission/src/machine_watch.rs::look", "crates/engine-admission/src/machine_watch.rs::watch"]
truth = ["memory", "file:machine-incident.json"]
```

- **Kind**: explicit. **Defined in**: `Incident` (`crates/engine-admission/src/machine_watch.rs::Incident`), `step_with_disk_measurement`
  (`open`), `open` (`open`), `failing` (`failing`), orchestrated by `look` (`look`) and the `watch`
  loop (`watch`).
- **Source of truth**: `Record.incident` and `Record.incident_volume` in memory, saved to `machine-incident.json`
  (`FILE`, `FILE`) with an atomic write (`save`, `save`).
- **Copies and derivatives**:
  - `disk_low()` (`disk_low`): read by `refuse_launch_on` (`crates/engine-admission/src/machine_watch.rs`) and by `domain_schedule_runner` (`save`,
    `measure_peaks`);
  - `carded` in `disk_room_for` (`disk_room_for`): with a disk incident open, the gate holds every start and return
    (`Hold::Disk`);
  - `has_space` (`has_space`) triggers `retake_waiting_for_space`.
- **States**:

| State | Encoding |
|---|---|
| No incident | `incident = None` |
| Disk open, not recovered | `Some{cause: Disk, healthy: 0}` |
| Disk open, one healthy sample | `Some{cause: Disk, healthy: 1}` |
| `Declared` (legacy) | `Some{cause: Declared}`: only from old files; closed on the first look |
| `Memory` (legacy) | discarded on load (`persisted_in`, `persisted_in`) |

  Product with the volume: `incident_volume = Some(mount)` when it was opened by a volume that is not the Mac's
  disk.
- **Events and guards**:
  - `look(sample)` with `measured_disk = valid_disk(boot) && measured_volumes` (`look`), where
    `measured_volumes` requires `volume_readings_fresh` if any volume is watched or learned;
  - `fixed` (the "I fixed it" answer on the card, `fixed`): **dead**. `Action::Log` only writes to the log
    (`act`) and no card ever exists, so `fixed` is always false and `release_declared` is never called from
    here;
  - `suspend_unmounted` (`crates/engine-admission/src/machine_watch.rs`): with a complete mount table lacking the incident's volume, it withdraws it.
- **Transitions**:

| From | Event [guard] | To / effect |
|---|---|---|
| None | sample with low disk (`failing`), even from cache | Open `healthy=0`; `Action::Log` |
| Open | unmeasured sample (`!measured_disk`) | Open `healthy=0` (`step_with_disk_measurement`) |
| Open | healthy measured sample | `healthy+1`; at 2, None + `Withdraw` + `Release` (`step_with_disk_measurement`) |
| Open | low measured sample | `healthy=0`; new card only on the first stop or with `fixed` |
| Open (volume X) | X absent from a complete table | None + `Withdraw` + `Release` (`look`) |
| `Declared` | any look | None (`declared_only`, `step_with_disk_measurement`) |

- **Rejected**: nothing typed. Invalid samples are ignored: they do not open on their own and they reset `healthy`.
- **Terminals**: none. None reopens with the next low sample.
- **Invariants**:
  - enforced: one incident at a time; a disk incident only closes with two consecutive healthy measured samples;
  - assumed: "one sample = one measurement". It does not hold, see F-ENGINE-6.
- **Persistence and restart**:
  - survive: `incident` (with `healthy`), `incident_volume`, `declared`, `volumes`, `build_volumes`, `peaks`,
    `stretches` and `sampled_at`;
  - `volume_mounts` goes back to `None`, so until the first mount table no absence can be confirmed.
- **Concurrency**:
  - `look` runs in `spawn_blocking` from the `watch` loop;
  - the gate reads `incident`, `disk_room_for` and `mac` from its own threads;
  - a `Mutex<Record>` protects the record, and each method takes it separately (no transaction across calls).
  - The loop wakes every 10 s (`TICK`), on `changed` (declarations, launches on volumes) and on **every domain
    revision** (`cards = domain.subscribe()`, `watch`, `watch`; `crates/engine-kernel/src/domain_runtime.rs::commit`). The gauges are
    published in another loop every 10 s (`crates/engine-ports/src/machine.rs::sample_loop`). A look may repeat the same
    `Machine`.

### M-ENGINE-12 · Waits declared for the machine (implicit, between the watch and the gate)


```toml state-machine
id = "M-ENGINE-12"
code = ["crates/engine-admission/src/machine_watch.rs::Declared", "crates/engine-admission/src/machine_watch.rs::waiters"]
truth = ["file:machine-incident.json", "file:admission.json"]
```

- **Kind**: implicit. **Defined in**: `Record.declared: BTreeMap<session, Declared{reason, resource, at, turn}>`
  (`crates/engine-admission/src/machine_watch.rs::Declared`, `Record`); the entry comes in through `agent_waiting_machine`
  (`crates/daemon-server/src/domain_bootstrap.rs::agent_waiting_machine`), which also calls `hold_back(.., Reason::Declared)`. The pause
  in the gate is part of M-ENGINE-2.
- **Source of truth / copies**: `declared` goes in `machine-incident.json` and the pause in `admission.json` (two
  copies of the same wait).
- **States**: declared, or forgotten. It is forgotten in `waiters` (`orchestrator_decision`) when the node has a later turn or
  `is_closed`, and in `Action::Release` (`tool_caller`).
- **Named paths**: a wait for the disk may name the path that could not be written. It is recorded before the wait
  (`name_full_path`, `admission.rs`), so the gate never lets the node back before it watches that path's volume; see
  M-ENGINE-30.
- **Notes**:
  - a session the engine no longer knows (no `turn` and no `is_closed`, for example after a restart) stays in
    `declared` forever. Harmless: it only supplies the names for a card that no longer exists;
  - `release_declared` is only called with `fixed`, which is dead (see M-ENGINE-11). `Declared` pauses depend only
    on their grace (M-ENGINE-2), and on the node having no work of its own running: a node whose own run is alive
    (suites waiting in the build queue) stays paused, since the machine having room is not what it waits for and
    waking it ended its turn with the run still queued and the unpresented pull request reminder firing. The pause
    ends when that run does.

### M-ENGINE-13 · Disk stretches per volume and estimates per project (implicit)


```toml state-machine
id = "M-ENGINE-13"
code = ["crates/engine-admission/src/disk_peaks.rs::Ledger", "crates/engine-admission/src/disk_peaks.rs::Stretch", "crates/engine-admission/src/disk_peaks.rs::Estimates"]
truth = ["file:machine-incident.json", "memory"]
```

Since `e7b898c30` only the Mac's own disk has stretches: the build-volume ledgers below are removed
(see M-ENGINE-15).

- **Kind**: implicit. **Defined in**: `Ledger{usable, stretches: TaskId → Stretch{project, used, peak, whole}}`
  (`crates/engine-admission/src/disk_peaks.rs::Ledger`), `Ledger::sample_excluding` (`sample_excluding`), `share` (`share`), `reserved` (`reserved`),
  `Estimates` (`Estimates`).
- **Source of truth**:
  - Mac disk: `Record.stretches` and `Record.peaks`, **saved** (`crates/engine-admission/src/machine_watch.rs::Record`);
  - build volumes: `Record.build_volumes` (estimates, **saved**, `Record`), `candidate_peaks` (in memory) and
    `volume_stretches` (**`#[serde(skip)]`**, `Record`).
- **States of a stretch** (per task and volume):

| State | Encoding |
|---|---|
| No stretch | the task is not in `stretches` |
| Whole | `whole = true` (started with a previous reading) |
| Start not seen | `whole = false` (first reading of the ledger, or first after a restart with no saved ledger) |

- **Transitions**:
  - No stretch --(sample, task in `working`)--> Whole if `usable.is_some()`, otherwise Start not seen
    (`crates/engine-admission/src/machine_watch.rs`);
  - --(sample, task no longer in `working`)--> No stretch; the peak is saved in `Estimates` only if it was whole
    (`crates/engine-admission/src/machine_watch.rs`);
  - --(gate decision, task over: cancelled, done, ending or closing)--> No stretch, before the next sample
    (`Ledger::end`, called by `Record::release` in `machine_watch.rs`); the peak is kept the same way and the
    record is saved;
  - the split of what was lost or gained is in `share`;
  - `measure_volumes` creates the volume ledgers (`crates/engine-admission/src/machine_watch.rs`) and discards them when the volume leaves
    the mount table (`crates/engine-admission/src/machine_watch.rs`).
- **Estimate** (`Estimates::estimate`): the average of a project's kept peaks, never under 1 GB; a project
  measured fewer than three times takes the larger of its own average and the average of every peak kept by the
  projects measured three times or more, and 8 GB while none is (decision
  `a-node-reserves-the-average-build-of-its-project`). The stored format (the list of peaks) is unchanged.
- **Invariants**:
  - what a node reserves is its project's average build, a minimum and not the worst case: a build larger than
    the average is not covered, and the disk's floor (`hold_for_disk`) holds the next turns when the estimates
    fall short;
  - "a working node carries on after a restart from what it took" (`crates/engine-admission/src/machine_watch.rs`): only holds on the Mac disk. See
    F-ENGINE-7.
- **Concurrency**: under the `Mutex<Record>`. `pace` samples (the `look` thread); a gate decision may end the
  stretches of tasks that are over, under the same lock.

### M-ENGINE-14 · Disk budget and reservations of the gate (implicit, in memory)

```toml state-machine
id = "M-ENGINE-14"
code = ["crates/engine-admission/src/machine_watch.rs::Record", "crates/engine-admission/src/machine_watch.rs::reserve_admission", "crates/engine-admission/src/machine_watch.rs::disk_room_for", "crates/engine-admission/src/machine_watch.rs::disk_decision"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**:
  - `disk_working` and `disk_grants` (Mac disk), `volume_working` and `volume_grants` (per volume)
    (`crates/engine-admission/src/machine_watch.rs::Record`, `Record`);
  - hysteresis flags `short`, `boot_short`, `swap_short` and `volumes_short` (`Record`, `Record`, `Record`, `Record`);
  - `reserve_admission` (`reserve_admission`), `disk_reserved_for` (`crates/engine-admission/src/machine_watch.rs`), `disk_room_for` (`disk_room_for`),
    `Record::volume_short` (`crates/engine-admission/src/machine_watch.rs`).
- **Source of truth**: memory only. Everything is lost on restart, like `admitted` in the gate (M-ENGINE-1).
- **Events**:

| Event | What it does |
|---|---|
| `admit` → `reserve_admission` | sets the grant of the key to one estimate: a new admission of the same task (start, resume, handover) replaces the one before instead of adding to it |
| `disk_decision` (the gate's snapshot) | first forgets the grant, the `disk_working` entry and the stretch of every task that is over (`admission::releases_disk`: cancelled, done, ending, closing or gone), then puts the snapshot's `working` (which include the `in_flight`) into `disk_working` and returns the room, what the head needs and each reservation (`DiskHolder`), most first |
| valid Mac disk reading (`measure_peaks`, `measure_peaks`) | clears `disk_working` and `disk_grants` |
| valid reading of a volume (`measure_volumes`, `crates/engine-admission/src/machine_watch.rs`) | clears those of that volume |

- **Guards**: needed = reserved + estimate of the next one (0 if it goes alone, `alone`) + low line (5 GB). With 2 GB
  of hysteresis once short (`crates/engine-ports/src/disk.rs::room_for`).
- **Who holds it**: the reservations behind a `Hold::Disk` travel with it (`holders`) to `LiveHold::Disk`
  (additive, `serde(default)`), the log line (task ids) and the orchestrator's text (every one); Tasks name the
  three that hold most.
- **Concurrency**: `disk_room_for` takes the lock three times (`crates/engine-ports/src/disk.rs`), and `pace` can empty `disk_working`
  between the first and the third. See F-ENGINE-10. Since `e7b898c30` it takes it once; `disk_decision` releases,
  counts and decides under that one lock, so a reading cannot empty the count midway.

### M-ENGINE-15 · Lifecycle of an observed volume (implicit, composite)


```toml state-machine
id = "M-ENGINE-15"
code = []
removed = true
```

**Removed in `e7b898c30`** by the user's decision of 2026-11-23: Alondra watches only the Mac's own
disk. `volumes`, `build_volumes`, the candidates, their stretches, grants and budgets, and the
incident's volume are gone; the fields an older daemon saved in `machine-incident.json` are ignored.
What follows describes the machine as it was audited.

- **Kind**: implicit, composite. **Defined in**:
  - `volumes` (mounts where a node was launched, **saved**);
  - `build_volumes` (learned, **saved**), `candidate_peaks`, `volume_spaces`, `volume_mounts` and
    `volume_readings_fresh` (memory);
  - `candidate_spaces`, `measure_volumes`, `watch_mount`,
    `refuse_launch_on`.
- **States of a volume**:

| State | Encoding |
|---|---|
| Unknown | in no set |
| Candidate | in `candidate_peaks` (memory only; measured while there are working nodes) |
| Learned | in `build_volumes` and in `volumes` |
| Watched by launch | in `volumes` without being in `build_volumes` |

  Presence, for the watched and the learned:

| Presence | Encoding | Effect |
|---|---|---|
| Mounted with budget | in `volume_mounts`, with a valid `volume_spaces` | normal |
| Mounted without budget | no valid reading | `refuse_launch_on` refuses every launch; `volume_short` holds with `free: 0` |
| Confirmed absent | complete table without it | its restriction and its incident are suspended |
| Presence unknown | `volume_mounts = None` or the table reading failed | treated as present |

- **Transitions**:
  - Candidate --(a stretch takes ≥ `LEARNED_BYTES` = 1 GB of the volume)--> Learned;
  - **there is no exit transition from Learned or Watched**: `build_volumes` and `volumes` are never pruned (only
    `candidate_peaks.remove`). See F-ENGINE-9.
- **Persistence and restart**: membership survives a restart; presence and budget do not. After a restart, every
  learned volume is Mounted without budget until the first look (documented in `admission.md`).

### M-ENGINE-16 · Handover of a `claude --bg` node to the Agent SDK (removed)

```toml state-machine
id = "M-ENGINE-16"
code = []
removed = true
truth = []
```

**Removed**: every release since 0.3.0 runs its nodes through the Agent SDK host, so no `claude --bg` node is left to
move. The daemon drops the `sdk_handover_steps` table when it opens a database that still has it.

### M-ENGINE-17 · Worktree ownership at launch (implicit, small)

```toml state-machine
id = "M-ENGINE-17"
code = ["crates/engine-kernel-api/src/launches.rs::own_worktree"]
truth = ["sqlite:task_worktrees", "sqlite:inherited_worktrees"]
```

- **Kind**: implicit. **Defined in**: `launches::own_worktree` (`crates/engine-kernel-api/src/launches.rs::own_worktree`).
- **Source of truth, in two places**:
  - a `task_worktree` row in the store (direct write);
  - `Task.worktrees` in the domain (`RecordTaskWorktree`), both in `DomainRuntime::set_task_worktree`
    (`crates/engine-kernel/src/domain_runtime.rs::read_current_task_context`).
- **States**:

| State | Encoding |
|---|---|
| No worktree | neither copy |
| Registered | store and domain |
| Only in the store | the direct write went in and the command was rejected |
| Task ended while starting | the worktree is deleted, except unsaved work (the intent) |

  See F-ENGINE-8.
- The rest of `launches.rs` (validations, prompts, canonical context) is pure stateless functions.

Second-pass coverage B (M-ENGINE-18..27): `crates/engine-live/src/{node_reports,sdk_live,codex_live,contexts,node_work}.rs`
(without the `mod tests`), `crates/engine-kernel/src/domain_runtime.rs` (production code) and
`domain_runtime/{seals,problems,capabilities,batch_operations,rejections,inbox,observers}.rs`,
`crates/daemon-engine/src/domain_transport.rs` (production code). To follow each guard, these were also
read, only in the cited span: `daemon-engine/src/{domain_holds,domain_messages,idle_compaction,gate,wiring}.rs` (`idle_compaction.rs` was removed by #507),
`engine-sdk/src/sdk_owner.rs` (capability revocation and seal consumption), `store/src/lib.rs` (permit issue on
commit), `cli/src/args.rs` (`hook`), and the plugin's hooks of that release.

Context that changes the severity of everything in `domain_transport.rs`: **no node runs on `claude --bg` any more**
(every node runs through the Agent SDK host), and the
hooks of an SDK node did not reach the daemon: `alondra hook` only refused, locally, what a node may never run, and
exited (the command is gone since the provider hosts refuse it themselves); the mod opened no connection and no
`node hold` under the SDK either (`plugin/hooks/register.ts`, removed since). What stayed alive of that transport
was: sessions the user drove with the plugin, `--bg` sessions of an earlier release, and the sandbox
(`register_probe`). That is why the findings about that file carry low probability. By the user's decision of
2026-12-08 Alondra supports neither of those sessions any more and the transport is removed (M-ENGINE-26): the node
plugin keeps no hook that reports or guards, and each provider's host refuses what a node may never run (`agent-host/node-veto.ts`).

Paths about to change: `DomainRuntime::of` (`crates/engine-kernel/src/domain_runtime.rs::of`, the Bazel layers work (phase 4d-runtime)) and
`domain_transport.rs` moves to the GitHub port (the Bazel layers work (phase 5-adapters-out), point 3). No finding below
depends on those lines. Already covered elsewhere and not repeated here: M-STORE-1 (outbox), M-STORE-3 (read index
publication), M-STORE-4 (dispatches/certainty), H-ENGINE-1 (concurrent takes of the same host; confirmed as
F-ENGINE-12).

### M-ENGINE-18 · Serialized write and domain publication (`DomainRuntime`, composite)

```toml state-machine
id = "M-ENGINE-18"
code = ["crates/engine-kernel/src/domain_runtime.rs::DomainRuntime", "crates/engine-kernel/src/domain_runtime.rs::commit", "crates/engine-kernel/src/domain_runtime.rs::own_projected", "crates/engine-kernel/src/domain_runtime.rs::publish"]
truth = ["sqlite:command_audit", "memory"]
```

- **Kind**: composite. **Defined in**: `crates/engine-kernel/src/domain_runtime.rs::DomainRuntime` (fields), `commit`
  (`commit`), `execute_bearer_once` (`execute_bearer_once`), `own_projected` (`own_projected`), `publish` (`publish`), `publish_batch_report`
  (`publish_batch_report`); `crates/engine-kernel-api/src/domain_runtime/observers.rs::CommitObserver` (`CommitObserver`).
- **Source of truth**: SQLite (`store: RuntimeMutex<Box<dyn Journal>>`). **Copies and derivatives** in memory:
  `snapshot: RwLock<Arc<ReadSnapshot>>` (state + index of the same revision), `changed`/`schedule_changed`/
  `snapshot_changed` (watch), `seals` (M-ENGINE-19). Reads without a writer go through `reads` (a read-only WAL
  connection).
- **Write paths** (all under `store`):

| Path | Who | Publishes | `changed` | `observers.changed` | `observers.committed` |
|---|---|---|---|---|---|
| `commit` (`execute*`, `execute_as_system`) | daemon, clients | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | if it changed and is not a replay (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) |
| `execute_bearer_once` | nodes and orchestrator (MCP) | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | same (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | **no** (documented in `crates/engine-kernel-api/src/domain_runtime/observers.rs::committed`) |
| `own_projected` | SDK owners (observations, controls) | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | if `domain_changed` (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | **no** | **no** |
| `publish_batch_report` | orchestrator batches | yes (`crates/engine-kernel-api/src/domain_runtime/observers.rs`) | **no** | no | no |
| `carries_out` of an observer | `PauseResume` (Resume of the gate's pause) | no (no commit) | no | no | no |

- **Order inside a commit**: (1) test-only `before_next_commit`; (2) `carries_out` without taking `store`;
  (3) `store` → approval lease (user or transport only) → `authorize` → `domain_content::prepare` (copies
  attachments) → SQLite commit; (4) `publish` (`published` observers under the lock, replacement of the `Arc`,
  `seals.wake`); (5) `seals.put`; (6) `changed.send_replace`; (7) release `store`; (8) `changed`/`committed` of the
  observers **outside** the lock.
- **States per command**: not seen → committed (with receipt) | replayed (`replayed`, same `Arc`, `publish` does
  nothing because of `ptr_eq`, `crates/engine-kernel-api/src/domain_runtime/observers.rs`) | rejected (`StoreError::Domain`, attachments discarded `crates/engine-kernel-api/src/domain_runtime/observers.rs`) |
  storage failure (attachments **not** discarded, see notes).
- **Invariants enforced**: one publication per commit and in commit order (all under `store`);
  `OwnerCommit::acknowledge` requires what was published to be `ptr_eq` to the committed state
  (`crates/engine-ports/src/journal/owner.rs::acknowledge`), so an owner's seals never come out before its state. Lock order:
  `authority` → `store` → lease (`bind_orchestrator :604-607`, `execute_bearer_once :996-1000`,
  `read_current_task_context :717-718`); no `store` → `authority` path was found.
- **Assumed**: that the `changed`/`committed` observers tolerate seeing a state older than the current one (they run
  outside the lock and two commits can be notified in reverse order). The three that exist (`Unattended`, `Retakes`,
  `ChosenAlways`) reread or are idempotent; no harm found.
- **Commands startup emits** (`open_observed :216-217`): `ReviewWaits` and `AcknowledgeRequestTasks`, with the
  observers already registered but the ports not yet wired. No harmful effect found.
- **Persistence and restart**: everything is rebuilt from SQLite (`load` + `ReadSnapshot::build`). Lost: `seals`,
  `rejections`, `held`, the orchestrator's counters.
- **Rejected**: typed (`StoreError::Domain`), except poisoned-lock panics, which shut the daemon down on purpose
  (`lock_or_exit`).

### M-ENGINE-19 · Seal queue for SDK owners (`Seals`, implicit, memory only)

```toml state-machine
id = "M-ENGINE-19"
code = ["crates/engine-kernel-api/src/domain_runtime/seals.rs::Seals"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `crates/engine-kernel-api/src/domain_runtime/seals.rs::Seals`.
- **Source of truth**: `clock::Monitor<Vec<Committed>>`. Each `Committed` carries dispatch and control permits,
  attempts, owner grants, recorded commands and observations (`crates/engine-kernel-api/src/domain_runtime/seals.rs::empty`).
- **States of a seal**: queued (per task) → taken by the owner of its task (`take`, `wait_for`) | forgotten
  (`forget_observations`, only observations of a host that ended, `forget_observations`) | discarded (a `take` whose result is
  ignored: `crates/engine-sdk/src/sdk_owner.rs::launch_prepared`, `end_unowned_host`).
- **Events**: `put` (only after publishing, `crates/engine-sdk/src/sdk_owner.rs`), `take_of` (part per task), `wake` (`failed`), `ring_on`
  (`crates/engine-sdk/src/sdk_owner.rs`).
- **Bells**: each SDK owner registers a `clock::Bell` for its execution (`Driver::new`, again on `rebind`); the
  queue keeps it weakly and drops it once the owner does. `put` rings the bells of the executions the commit issued
  something for (`executions`, `TakeoverTurn`), and `wake` (an owner told to stop, a turn the admission gate gave a slot)
  rings every bell. An owner waiting for its host (`readable_unless_rung`) ends that wait at once instead of after
  its `WAKE` look; a ring counts it as working before it runs, as a monitor notification does. A ring while the
  owner does something else ends its next wait at once; ringing decides nothing, the owner takes what is queued.
- **Persistence and restart**: everything is lost. The store reissues dispatch and control permits on **every**
  commit that touches the task (`crates/store/src/lib.rs::commit`: `control_permits` of all `prepared`, and the permit of
  the next offer), and `reissue_permit` on adoption (`crates/engine-sdk/src/sdk_owner.rs::launch`, `launch_admitted`). That is why a lost or discarded
  seal is recovered on the next commit that touches the task (checked; see the refuted list below).
- **Concurrency**: one monitor; owners wait with `wait_for` (condvar) or on their bell while they wait for their host.
  The bells have their own mutex, taken after the monitor is released. Nothing prunes the seals of a task without an
  owner: they stay until an owner takes them (see H-ENGINE-9).

### M-ENGINE-20 · Producer capability registry (`Authority` + `domain-capabilities.json`, explicit)

```toml state-machine
id = "M-ENGINE-20"
code = ["crates/daemon-support/src/domain_authority.rs::Authority", "crates/engine-kernel/src/domain_runtime/capabilities.rs::load", "crates/engine-kernel/src/domain_runtime/capabilities.rs::persist"]
truth = ["memory", "file:domain-capabilities.json"]
```

- **Kind**: explicit. **Defined in**: `crates/engine-kernel/src/domain_runtime.rs::issue`; `crates/engine-kernel/src/domain_runtime/capabilities.rs::live_agents`.
- **Source of truth**: memory (`authority: RuntimeMutex<Authority>`) + file `domain-capabilities.json` (SHA-256
  digests only, `0600`, no links, atomic write with `fsync` of file and directory, `persist`).
- **States of a capability**: issued (memory and disk) → revoked (by digest, by agent, or end of the orchestrator's
  execution) | withdrawn on open (agent with no possible host, `live_agents :33-44`; earlier orchestrator executions,
  `load`) | different epoch (the whole file is ignored, `load`).
- **Guards**: `bind_agent` requires the agent to exist (`crates/engine-kernel/src/domain_runtime/capabilities.rs`) and **revokes the previous one of the same
  agent** before issuing (`crates/engine-kernel/src/domain_runtime/capabilities.rs`); with the registry full it withdraws those of agents without a host (`crates/engine-kernel/src/domain_runtime/capabilities.rs`).
  `persist_issued` forgets in memory what it could not write (`crates/engine-kernel/src/domain_runtime/capabilities.rs`); a revocation that is not written stays
  only in memory (documented decision `crates/engine-kernel/src/domain_runtime/capabilities.rs`).
- **Capacity card**: `raise_capacity_card` / `settle_capacity_card` (`crates/engine-kernel/src/domain_runtime/capabilities.rs`), check and raise outside the
  `authority` lock.
- **Persistence and restart**: the pruning in `load` is written before serving. An unwritten revocation (full disk)
  comes back to life on restart if the agent is still "alive" for `live_agents`.
- **Concurrency**: `authority` is held during a whole bearer commit (`crates/engine-kernel/src/domain_runtime/capabilities.rs`), so a concurrent revocation does not
  overtake an already authorized write.
- **Revocation by agent vs. by digest**: `EndedCapability` revokes by digest (`crates/engine-sdk/src/sdk_owner.rs::EndedCapability`), but
  `host_ended` (`host_ended`, from `lost`, `lost`) and `Unadmitted::drop` (`drop`) revoke **by agent**, that
  is, whatever capability is current, whoever holds it (H-ENGINE-8).

### M-ENGINE-21 · Streak of rejected cards (`Rejections`, implicit, memory)

```toml state-machine
id = "M-ENGINE-21"
code = ["crates/engine-kernel/src/domain_runtime/rejections.rs::Rejections"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `crates/engine-kernel/src/domain_runtime/rejections.rs::REJECTIONS_BEFORE_PROBLEM`.
- **States**: `(owner, interaction_id) → n`. A domain rejection (except `no_effect`) adds; a success deletes the
  entry; on reaching exactly 3 it warns the orchestrator once with id `refused-{owner}-{card}` (`tell_orchestrator`,
  idempotent by id). An accepted question or delivery withdraws those warnings.
- **Persistence and restart**: lost (the streak starts from zero). No invalid states found; entries of a card that
  never succeeds are never deleted (small growth).

### M-ENGINE-22 · Alondra's own cards (`problems.rs`, `inbox.rs`)

```toml state-machine
id = "M-ENGINE-22"
code = ["crates/engine-ports/src/runtime.rs::raise_problem", "crates/engine-ports/src/runtime.rs::withdraw_problem", "crates/engine-ports/src/runtime.rs::tell_orchestrator"]
truth = ["derived"]
```

- **Kind**: implicit. **Defined in**: `crates/engine-ports/src/runtime.rs::raise_problem`, `crates/engine-kernel/src/domain_runtime/inbox.rs::close_request_by_system`.
- **Idempotency**: the card id is the command id (`raise-{id}`, `tell-{id}`, `ask-{id}`, `notice-{id}`), so two
  concurrent raises of the same id resolve as a replay or an idempotency conflict in the store. `withdraw_problem`
  uses `withdraw-{id}-{revision}`.
- The prior `contains_key` check (`crates/engine-ports/src/runtime.rs::raise_problem` and equivalents) is only a shortcut: the store decides.

### M-ENGINE-23 · What is known live about a session (`Reported` in `Reports`, implicit, memory)

```toml state-machine
id = "M-ENGINE-23"
code = ["crates/engine-ports/src/node_reports.rs::Reported", "crates/engine-live/src/node_reports.rs::Reports"]
truth = ["memory"]
```

- **Kind**: implicit, composite. **Defined in**: `crates/engine-ports/src/node_reports.rs` (state, read by the engine
  through the port `LiveReports`), `crates/engine-live/src/node_reports.rs` (`record`, `apply_on`, `apply_sdk`, `apply_codex`, `apply_with`, `sdk_ended`).
- **Source of truth**: memory only (`Mutex<HashMap<String, Reported>>`); the domain never records it (`crates/engine-live/src/node_reports.rs`). Three
  producers: the SDK host (`sdk_live::feed`), Codex's (`codex_live::feed`) and Antigravity's (`antigravity_live::feed`, through
  `Reports::apply_with`), all reached from `daemon-engine/src/wiring.rs` (`SdkEngine::feed`) through `LiveReports::host_said`
  (`engine-live/src/port.rs`).
- **Composite states**: `known` (`started_at`) × `ended` (tests only) × `in turn` (`working_since`/`tool`) × `background work`
  (`background`, `background_known`). The mod's connection, its process and the `halt` it derived went with the
  `claude --bg` mod (M-ENGINE-26).
- **Transitions**: only a `SessionStart` report makes a session known (`apply_on`), and since the mod went no
  producer sends one: `loaded_in`, `loaded_by` and `loaded_for` send it for tests. So `is_node` and
  `started_with_a_launch_key` read false for every real session, and `launched_by_alondra`
  (`crates/daemon-engine/src/live.rs`) rests on the launches the store recorded and the scheduled runs. `ended` is the
  same: only a `SessionEnd` report sets it (`record`), no producer sends one, and nothing outside tests reads it. When a host
  ends, `sdk_ended` stops every background run (`Stopped`) and empties the tool and readings, without setting `ended`;
  `TurnStart`/`TurnComplete`; `ToolStart` replaces the single `tool` slot; `ToolEnd` empties it only if the id matches
  (`crates/engine-live/src/node_reports.rs::record`).
- **SDK/Codex/Antigravity**: `sdk_live::observe`, `codex_live::observe` and `antigravity_live::observe` translate messages
  into the same `Reported`. Only Codex and Antigravity set `working_since`; Claude's (`sdk_live`) never does. When a host ends,
  `sdk_ended` clears tool, background and readings (`crates/engine-live/src/sdk_live.rs::ended`,
  `crates/engine-live/src/codex_live.rs::ended`, `AntigravityReadings::end`).
- **What it decides**, by field (every production reader, through `LiveReports::session` or the admission port's
  `Engine::report` in `crates/daemon-engine/src/wiring.rs`):
  - `working_since` (Codex and Antigravity only): `crates/engine-admission/src/pauses.rs::look` ends the pause of a node
    whose turn started after it, unless the pause holds (user, memory), and keeps that turn as `turn_since` when it holds;
    `crates/engine-admission/src/admission.rs::hand_pauses` hands the end to the domain as `NodeEvent::Resumed`.
    `crates/engine-admission/src/admission.rs::Admission::hold_back` records the turn under way as `turn_since`, so it does not count as a new one.
    `crates/engine-admission/src/pauses.rs::stop` reads it too, but only for a node outside the host (`through_sdk` false: a `claude --bg` node),
    which no producer reports, so there it is always empty.
  - `tool` (as `NodeReport::running`): `crates/engine-admission/src/pauses.rs::cut_of` would name the command such a node was in the middle of
    for `resume_text`; `stop` reads it only for a node outside the host, so it decides nothing today.
  - `cwd`: `crates/daemon-engine/src/cleanup.rs::worked_in` and `open_task_works_in` keep a worktree a node of another open
    task works in; `crates/daemon-engine/src/node_exit.rs::user_closed` hands it to `take_out`, which sends it as the
    `cwd` of `Command::ReleaseTask`; `crates/daemon-engine/src/domain_orchestrator_tools.rs::node_folder` picks it as the
    relaunch folder when Claude Code made no worktree for the node.
  - `model`: `crates/daemon-engine/src/domain_orchestrator_tools.rs::send` records its family as the model of the `Send` decision.
  - `answer`: `crates/daemon-engine/src/wiring.rs::Engine::last_words` gives it to `crates/engine-orchestrator/src/stall_context.rs::context`,
    which shows the orchestrator a stalled node's last words.
  - `codex`: `crates/engine-live/src/codex_live.rs::feed` passes the readings to `update_context`, which keeps or forgets
    what the task's context measured.
  - `job_dir`: `crates/daemon-engine/src/node_exit.rs::session_ended_in` reads it first, but no producer sets it, so it always falls back to
    `job_state::locate`.
  - Silent-work detection (M-ENGINE-31) also reads these observations as
    progress evidence. `successful_turns` increases only on a verified successful root result (Claude), or a
    completed active root turn without an error (Codex); child results and repeated Codex completions do not
    increase it. `SdkEngine::feed` compares that sequence around `host_said` and resets the provider's automatic
    network-recovery budget only when it increases. A local tool hook or a connectivity probe cannot reset it.
  - Everything else is display: the state and label come from the domain
    (`crates/daemon-server/src/views/live.rs::node_row`, which reads `cwd` and `started_at` only to show a row);
    `Reported` supplies tool, summary, background counts, activity (`crates/engine-live/src/port.rs::threads`), the reading
    (`daemon-engine/src/server_api.rs`), workflow transcripts (`crates/daemon-server/src/views/node_rows.rs::has_external_source`)
    and the orchestrator's overview (`crates/daemon-engine/src/domain_orchestrator_reads.rs::model_of`, `sdk_node_row`).
- **Persistence and restart**: lost. An adopted SDK node does not know the tool or background work it
  had in progress until the next message that names them.
- **Concurrency**: every report goes through `record` under the one mutex; each host feeds its own session in the
  order its messages arrive.

### M-ENGINE-24 · Work of a node (`NodeWork`: subagents, workflows, finished tasks, steps; implicit)

```toml state-machine
id = "M-ENGINE-24"
code = ["crates/engine-ports/src/node_work.rs::NodeWork", "crates/engine-ports/src/live_view.rs::StepStatus"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `engine-ports/src/node_work.rs`.
- **States per subagent/workflow**: running (`end: None`) → finished (`Finished|Failed|Stopped`); never reopened
  (`agent_started` on a finished one only updates the description, `crates/engine-ports/src/node_work.rs`). Limits: 5 finished, 20 running
  (`keep_recent`, the oldest is discarded).
- **Steps**: `step_created`/`step_updated`/`steps_listed`; `Deleted` deletes; the whole list replaces.
- Display only. No findings.

### M-ENGINE-25 · Context measure (`Contexts`, explicit; its idle compaction was removed by #507)

```toml state-machine
id = "M-ENGINE-25"
code = ["crates/engine-live/src/contexts.rs::Contexts"]
truth = ["memory", "file:context-readings.json", "file:model-windows.json"]
```

At the audited commit (kept for history; the current state is the last bullet):
- **Kind**: explicit. **Defined in**: `crates/engine-live/src/contexts.rs::contexts`; `crates/daemon-engine/src/idle_compaction.rs`.
- **Source of truth**: memory (`measured`) + `context-readings.json` (`last`: tokens, request time, cache,
  `compactable`). Saved whole and atomically; entries older than 7 days relative to the newest request are pruned.
- **States of a task's last request**: unknown → measured (`compactable=true`, after `Answered` with delivery time
  and cache) → spent (`spend`, compaction requested) | forgotten (`forget`: host ended, `compactable=false`) |
  deleted (`Compacted`, or `launched` with `StartKind` ≠ `Resumed`).
- **Transition that acts**: `compact_due` requests `CompactConversation` when the task rests (lifecycle `Resting`,
  resource available, no pause), has ≥ 200 000 tokens and ≤ 2 min remain before the cache expires. `spend` is
  recorded **before** the command runs (`crates/daemon-engine/src/idle_compaction.rs`): a refusal or a failure loses that compaction
  (documented decision: "at most once per rest").
- **Persistence and restart**: `last` survives; `measured` does not.
- **Re-checked after #507** (at `3fc0370ea`): the idle compaction is gone (`daemon-engine/src/idle_compaction.rs`,
  `Command::CompactConversation`, `compact_guard`, `Contexts::readings`/`spend` and `LastRequest::compactable` were
  removed). What is left is a measure, with no transition that acts on its own:
  - **Defined in**: `crates/engine-live/src/contexts.rs::Measured`; `LastRequest { tokens, requested_at, cache_ms }`
    (`engine-ports/src/sdk.rs`).
  - **Source of truth**: memory (`measured`) + `context-readings.json` (`last`), saved whole and atomically
    (`crates/engine-live/src/contexts.rs::save`); entries 7 days older than the newest request are pruned. A file written by an older
    release still loads: the extra `compactable` field is ignored, and an unreadable file loads as empty
    (`persisted_in`). The last context window a session reported, by account and by the model it was asked to run,
    is kept in memory (`reported`) and in `model-windows.json`, saved whole and atomically when it changes
    (`report_window`); a handover to that model reads it when the account's catalog gives no window.
  - **States of a task's last request**: unknown → measured (`observed` with `Answered`, a request time and a cache,
    `observed`) → deleted (`ContextEvent::Compacted`, a compaction the provider reports, `observed`; or `launched`
    with a `StartKind` other than `Resumed`, `launched`). `forget` (host ended) now only drops `measured` and keeps
    `last` (`forget`); before, it also marked it as not compactable.
  - **Who reads `last`**: `session_refresh::refresh` (`crates/engine-sdk/src/sdk_owner/session_refresh.rs::refresh`,
    called inside the dispatch's handoff gate): a Claude conversation of at least 100 000 tokens whose cache expired
    and that has a pending input starts a new session through a `Refresh` provider transition instead of resuming
    (`starts_anew`, `starts_anew`). Without a stored reading it derives one from the session's transcript.
    Before that, a host that replaces an ended one first checks the session's history is in the
    profile Claude starts with; when it is not, a `Refresh` starts whatever the cache (M-ENGINE-7).
  - **Upgrade**: a `Compacted` record committed before #507 keeps its staged `/compact` input, which still reaches
    the host once (M-LIFE-1).
  - No invalid state found.

### M-ENGINE-26 · Hook transport and connection of the `claude --bg` mod (`domain_transport.rs`, composite, inherited)

```toml state-machine
id = "M-ENGINE-26"
code = []
removed = true
truth = []
```

**Removed** by the user's decision of 2026-12-08: Alondra no longer supports Claude sessions that load its plugin by
hand nor `claude --bg` nodes; every node runs through the Agent SDK host. The hook socket (`hooks.sock`), the node
mod, `alondra node event|connect|ack|hold` and every hook the plugin had then are gone (the two it has today, which
make subagent worktrees, came later: [worktrees.md](worktrees.md)). The daemon's leftovers of the mod went with them: its connection state, the pushes down its
connection and the `stop_blocks` table, which the daemon drops when it opens a database that still has it. What
follows describes the machine as it was audited.

- **Kind**: composite. **Defined in**: `crates/daemon-engine/src/domain_transport.rs`.
- **Sub-machines**:
  - **Node connection** (`node_connection :278-348`): hello → `connect_node` (number) → writes the pending outbox
    lines once per connection (`pending_lines :382-401`, per-connection `sent` set) → mod ack → `hand_over` claims
    and ends as `Handed` (`crates/daemon-engine/src/domain_transport.rs`, under `store`). A newer connection replaces the previous one (`crates/daemon-engine/src/domain_transport.rs`,
    `crates/daemon-engine/src/domain_transport.rs`).
  - **Sustained card** (`node_hold :221-272`, `answer_after_recording :165-186`): published → waiting for answer |
    withdrawn if the hook goes away (per `withdraw_when_gone`) → answered.
  - **Held end of turn** (`hold_back :642-661`): counter `stop_blocks(task) = (n, marker)` in SQLite; reset when the
    marker changes (order of the node's last card); at `n ≥ 3` it lets it stop, and the stopped node is a case for
    the orchestrator (`start_failures.rs`), never a card for the user.
  - **Task start by first activity** (`start_assigned :541-557`): `StartTask` with the read's `expected_revision`; a
    conflict is only logged and the next hook retries it.
  - Messages held for the next Stop (`DomainRuntime.held`) had no writer in production and were removed in #624
    (F-ENGINE-11).
- **Source of truth**: outbox in SQLite (M-STORE-1), `stop_blocks` in SQLite, `Reports` in memory.
- **Persistence and restart**: `stop_blocks` survives; connections and `Reports` are rebuilt when the mod
  reconnects; `release_orphans` releases at startup the sustained cards left without a hook (`crates/engine-kernel-api/src/start_failures.rs`).
- **Concurrency**: everything that touches the domain goes through `hook_work` (one thread) or `guard_work` (two
  threads, read only for `PreToolUse`).

### M-ENGINE-28 · Holds of an SDK task on its provider and their probe (`ProviderHold`, explicit; added after #540)

```toml state-machine
id = "M-ENGINE-28"
code = ["crates/domain-model/src/provider_access.rs::ProviderHold", "crates/domain-model/src/provider_access.rs::hold_on_claude", "crates/domain-model/src/lifecycle.rs::hold_after_failure", "crates/daemon-engine/src/provider_access.rs::Schedule", "crates/domain-model/src/provider_access.rs::account_to_go_on"]
truth = ["derived"]
```

At `68770a298`; this machine was outside the audited scope (M-ENGINE-9 pointed at it) and is described here because
#540 changed it.
- **Defined in**: `ProviderHold { SignedOut, Outage, Usage }` (`domain-model/src/provider_access.rs`, owners in `owner`:
  the user for a sign-in, `Capacity(ClaudeApi)` / `Capacity(Usage)` otherwise); the hold's card
  (`SystemCard::ClaudeSignedOut | ClaudeOutage { quiet, detail, said } | ClaudeUsage { resets_at }`,
  `crates/domain-model/src/system_card.rs::SystemCard`); the task's pause in the lifecycle (`Paused { card, owner }`); the schedule
  `daemon-engine/src/provider_access.rs` (`Schedule::due`, `run`). Failures come from the provider's turn end
  (`TurnOutcome::ApiFailed(ApiFailure { error, status, resets_at, detail, said })`, `provider-contract/src/lib.rs`)
  through `hold_after_failure` (`crates/domain-model/src/lifecycle.rs::hold_after_failure`).
- **States per task**: not held → held (last hold record of its journal is `Paused` on a hold card, its lifecycle
  still waits on that `Pause` card, and the card's credential cause is current: `claude_held`)
  → probing (the schedule or `claude_answered` resumed it: last hold record is `Resumed`, no `TurnEnded` since;
  `last_hold`) → not held when its next turn ends, or held again.
- **Transitions**: `hold_on_claude` opens a hold card and the pause; an existing pause on the same hold
  stays, an outage gives way to a sign-in or a limit (`PauseEnded` of the old card), any other pause stands.
  `probe_provider` (command `ProbeClaudeAccess`) resumes the oldest held task of a wait and withdraws its
  card; `claude_answered` resumes every task the same wait held once the model answers (for Codex only the task
  that answered); the user's answer to the card resumes that task (`settle_claude_card`).
- **Probe schedule** (memory only, lost on restart): one wait per (provider, hold, account). An outage is probed
  every `OUTAGE_PROBE` = 2 min, subject to M-ENGINE-31's shared provider budget. Claude and Codex first need
  a successful unauthenticated HEAD connectivity check; an HTTP 4xx still proves transport connectivity,
  whereas an HTTP 5xx or transport failure delays the retry. Providers without a known connectivity
  endpoint keep their native metadata probe. A sign-in is never retried. A usage limit has no retry interval: it is probed only on an
  event, the reset time its provider gave passing (once, when it is later than the latest refusal) or a reading of
  that account measured after the latest refusal, and after the schedule's last send, that shows room
  (`has_room`). While a task the schedule sent since the latest refusal still runs its turn, the rest wait. The
  refusal time is the commit time of the revision that raised the hold's card (`Journal::revision_times`), so it
  survives a restart and reads the same for holds an earlier version stored.
- **Way out by moving** (a Claude task, `account_to_go_on`, `crates/domain-model/src/provider_access.rs::account_to_go_on`): only while the user turned on
  moving a node (`WaitingTask.moving_on`, `options.toml` `move_when_exhausted`, off by default; while off the hold keeps
  only its other ways out), a task a usage limit holds goes on with another account of its provider when waiting would
  lose its prompt cache: `waiting_keeps_the_cache`
  (`waiting_keeps_the_cache`) keeps it waiting only when the cache expires after the limit resets; an unknown reset or an unknown last
  request counts as a lost cache. The other account must have room, offer the task's pinned model, read the task's
  conversations, and the task must not be pinned to its account (`TaskSelection.account_pinned`,
  `crates/core/src/model_selection.rs::TaskSelection`, set by a user's move, `crates/domain-model/src/task_selection.rs::moved_selection`; stored with the selection, absent
  in older rows reads `false`). The move is an M-ENGINE-7 `Kind::Move` that resumes the session; the hold ends when
  the target starts.
  - Q5 (restart): the cache's expiry is the task's last request (`crates/engine-live/src/contexts.rs::last_request`), which the daemon
    keeps in `context-readings.json` (`crates/engine-live/src/contexts.rs::FILE`, read back by `persisted_in` `persisted_in`), and the reset is the hold's
    or the meter's (`held_resets_at`, both in SQLite), so a restarted daemon decides the same.
  - Q1 (source of truth): the option lives in `options.toml` only; `destination` reads it on each look, so turning it
    on moves a held task on the next `pass` or resume, and turning it off leaves a move already requested to finish.
  - Q7 (time): the comparison of two instants is the rule the user chose («move if the cache expires first»); it runs
    only on a `pass` or a resume, never on its own timer, and a task it leaves waiting still has the reset or a reading
    as its way out.
- **What #540 changed**:
  - An outage card of a Claude task is **quiet** until Alondra's retry failed too: `quiet = provider is Claude && !retried_on_outage(task)`
    (`a_context_write_between_reading_and_validation_is_not_missed`, `retried_on_outage` `observed`: the task's last hold record is `Resumed` on an outage card and its turn
    has not ended since). `shown_claude_cards` leaves quiet cards out (`context_changes_cover_the_last_request_and_deletions_without_changing_legacy_versions`), so `grouped_away` hides them from
    the inbox (`context_readers_keep_independent_cursors_across_coalesced_changes`); `claude_waiting` still counts them. The probe still runs for a quiet card, because
    `claude_held` does not look at `quiet`. Codex keeps a loud card on the first failure.
  - The card keeps Claude Code's finer code and words (`detail`, `said`, at most 300 characters) and says "check this
    Mac's internet" when `detail` is `connection_failed` (`crates/domain-model/src/api_failure.rs::unreachable_api`).
  - Claude's normalizer no longer ends a turn as failed when Claude Code wrote an API error and then the model
    answered in the same root turn (a response lost while the Mac slept): any later root assistant message without
    `error` clears it (`crates/provider-claude/src/normalizer.rs::fold`), and `ModelAnswered` is then emitted.
- **Persistence and restart**: the cards (with `quiet`, `detail`, `said`, stored as JSON in `system_card`) and the
  pauses live in SQLite; an outage card stored before #540 reads as a loud one with no detail (the enum is tagged by
  `kind`, the new fields default). The schedule's timing is lost.
- **Checked, no invalid state found**: a quiet card that is never probed would be a task waiting on a hidden card,
  but the probe set (`claude_held`) and the hidden set (`shown_claude_cards`) use the same credential test
  (`current_hold_credentials`), and a card with a stale credential is not hidden (it is not `grouped_away`).
  Assumed, not checked (it depends on Claude Code): that Claude Code never writes a root assistant message without
  `error` after a real, final API error of the same turn; if it did, that outage would read as a completed turn and
  open no hold.

### M-ENGINE-29 · Card for a queue that memory holds with no node working (`memory_card`, implicit, memory only)

```toml state-machine
id = "M-ENGINE-29"
code = ["crates/engine-admission/src/machine_watch.rs::memory_step", "crates/engine-admission/src/machine_watch.rs::reconcile_memory_card", "crates/engine-admission/src/admission.rs::memory_holds_idle_queue"]
truth = ["derived"]
```

- **Kind**: implicit. **Defined in**: `Record.memory_card: Option<String>` (`crates/engine-admission/src/machine_watch.rs::Record`, never saved), the pure
  decision `memory_step(held, card)` (`memory_step`) over `MemoryCard { None, Open, Answered }` (`MemoryCard`), read from the domain by
  `memory_card_state` (`memory_card_state`), raised by `raise_memory_card` (`raise_memory_card`) and driven by `reconcile_memory_card` (`reconcile_memory_card`) at the end
  of `look`, after the sample was announced.
- **Source of truth**: the gate and the domain. `held` is `Admission::memory_holds_idle_queue` (`crates/engine-admission/src/admission.rs::memory_holds_idle_queue`): the gate's
  hold is memory (not an unmeasured Mac), no node works and none is starting. The card itself is a domain interaction; `memory_card`
  only remembers its id and is derived: a restart loses it and `withdraw_strays` (`live`) withdraws any machine card left open.
- **States**: no card; open card; answered card.
- **Transitions**:

| From | Event [guard] | To / effect |
|---|---|---|
| no card | held | open card (`still = false`) |
| answered card | held | new open card (`still = true`) |
| open card | not held (the gate admits, a node works or the queue is empty) | withdrawn, no card |
| answered card | not held | no card |
| open card | held | stays; no second card |

- **Rejected**: a failed raise leaves no card and the next look tries again. Nothing is applied twice: the card id carries the
  time it opened and an answer to a card that was withdrawn finds `MemoryCard::None`.
- **Terminals**: none; the next hold opens a new card.
- **Invariants**: at most one memory card is open; no card while a node works or starts (memory then only paces starts); no
  timer decides anything: the card follows what the gate measures at each look.
- **Persistence and restart**: nothing persists. After a restart the stray card is withdrawn and, if memory still holds an idle
  queue, the first look opens a new one.
- **Concurrency**: `look` runs in `spawn_blocking` from the watch loop. `reconcile_memory_card` reads the gate's snapshot (which
  reads the store) after `sampled.notify_one()`, so a held view cannot stop the samples
  (`runtime_progress_a_held_view_and_hook_recording_do_not_stop_guards_or_machine_samples`). It is the only writer of `memory_card`.

### Findings

#### F-ENGINE-1 · The slot of an admitted start expires after 3 min even if the node does not exist yet: the gate admits above the limit
**Class**: CONFIRMED · **Severity**: S2 (work above the limit, recovers by itself) · **Probability**: low to medium.
It needs a launch that takes more than 3 min between admission and `AdmitExecution`. That span includes
`task_worktrees::ready`, `storage_for`, `isolate` (git worktree, maybe a fetch), `ensure_trusted` and
`require_initial_check`. It happens with large repos, slow disks or a slow network. · **Overlap**: the model
(`crates/machine-model`) reimplements the gate (`docs/architecture/task-states.md`), so it does not see this. New evidence.
No related changes in the `git log` of `admission.rs`. No task in the related-coverage notes touches
`snapshot_locked` or `IN_FLIGHT`. Issues #374 (daemon response under load) and #334 (load test with a saturated
machine) create exactly the conditions in which a launch exceeds 3 min, but do not cover the slot. New evidence for
both.
**Status**: FIXED in `e7b898c30` (G4, #521). `holds_slot` keeps an admitted start's slot past `IN_FLIGHT` while its task's launch is under way; `IN_FLIGHT` alone still decides the memory reserve. Test: `engine-admission` `admission::tests::a_start_whose_launch_outlasts_three_minutes_keeps_its_slot_until_the_launch_ends`, failing with the fix removed (it admitted t2 above the limit) and passing with the fix.
- **Invalid state/transition and broken invariant**:
  - "A reservation has no timer: it holds while its node waits and its host lives"
    (`docs/architecture/admission.md`);
  - "at most `max_working_nodes` active nodes".
- **Evidence**:
  1. `admit` pushes `(key, now)` to `admitted` (`crates/engine-admission/src/admission.rs::admit`).
  2. `snapshot_locked` counts an admitted `Key::Task` only if `now - at < IN_FLIGHT` and
     `task.agent_id.is_none()` (`snapshot_locked`).
  3. `working_tasks` only counts tasks with an agent (`slot_tasks` over `index.slots()`, `slot_tasks`). Between
     admission and `RegisterAgent`/`AdmitExecution` (`crates/engine-sdk/src/sdk_owner.rs::session`) the task has no agent.
  4. During the launch, `pass_at` is blocked waiting for `launch` (`launch`). The other admitting callers stay
     active: `ask` from `crates/engine-sdk/src/auto_launch.rs::pass`, `crates/engine-sdk/src/domain_schedule_runner.rs::dispatch_pending`, `crates/engine-sdk/src/provider_transition.rs::admitted` and
     `crates/daemon-engine/src/domain_orchestrator_tools.rs::launch_guarded`, and `may_take_turn`, which calls `grant_turns` on its own
     (`crates/engine-admission/src/admission.rs::may_take_turn`).
- **Minimal sequence** (limit 1):
  1. A is in `launch_queue`. `pass_at` admits it and `launch` starts (`Launching::begin`, so `is_launching` is
     true and it does not count as `waiting_again`).
  2. A's `isolate` takes more than 3 min.
  3. At t = 3 min + epsilon, `auto_launch` calls `ask` for B: `working` = 0 (A is no longer in `in_flight` and has
     no agent) and B passes.
  4. A registers its agent: there are 2 active nodes with limit 1. The same happens with a turn granted by
     `may_take_turn`.
- **Variant from the other side** (phantom slot, same root): see F-ENGINE-2.
- **Impact**: work above the limit, which recovers by itself.
- **Deterministic test and ablation**: a test in `engine-admission`/`engine-sdk` with a real `Admission`,
  `Tuning { limit: Fixed(1), spacing: 0 }` and a virtual clock. Without launching anything: `ask(Key::Task(A), t0)`
  returns Ok and A still has no `agent_id`; then `ask(Key::Task(B), t0 + IN_FLIGHT)` must return
  `Err(Hold::Slots)`. Today it returns `Ok`. For the ablation, remove the `now - at < IN_FLIGHT` filter at `snapshot_locked`
  for `Key::Task` while the task is still in `asking`/`is_launching`.
- **Expected fix and files**:
  - the reservation of a `Key::Task` lives until its task has a node, or until an explicit `not_started` or
    `forget`, never by clock;
  - `IN_FLIGHT` stays only for the **memory** reservation (`observed_in_flight`), which is a time-based estimate;
  - files: `admission.rs` (`snapshot_locked`, `admit`, `carries_slot_over`) and `admission.md`.

#### F-ENGINE-2 · `auto_launch` admissions that never launch hold a slot for up to 3 min
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low. It depends on races with the claim of the row or on
a plan that disappears. · **Overlap**: issue #352 ("Close the create_task / auto-launch race for priority") touches
the same step of `auto_launch::pass`, but is about order by priority, not the slot that stays held. If #352 rewrites
that loop, the `Admitted` guard should go in there. New evidence. No task in the related-coverage notes covers it.
**Status**: FIXED in `e7b898c30` (G4, #521). An `Admitted` guard in `auto_launch::pass` calls `not_started` on every exit after an Ok `ask` that does not launch. Test: `engine-sdk` `auto_launch::tests::an_automatic_start_that_gives_way_gives_its_slot_back` (an automatic start that gives way to a launch already under way), failing with the guard removed (1 slot held with no node) and passing with it.
- **Invalid state/transition and broken invariant**: "A start the gate let through that did not start … holds no
  slot" (`crates/engine-admission/src/admission.rs::not_started`, `not_started`).
- **Evidence**: in `crates/engine-sdk/src/auto_launch.rs::pass`, after `gate().ask(...)` = Ok:
  - `claim_auto_launch` returns false and does `continue` (`pass`);
  - `begin_launch` returns `None` and does `continue` (`pass`);
  - `plan` is `None` and does `continue` (`pass`).
  None of them calls `not_started`. `settle` (`settle`) does not call it either for `usage_exhausted`,
  `plan_review_pending` or `conflict`. The `admitted` entry counts in `in_flight` while the task has no agent
  (`crates/engine-admission/src/admission.rs::snapshot_locked`) until `IN_FLIGHT` expires it. Meanwhile, a repeated `ask` for the same key returns
  `Ok` without checking anything (`ask`).
- **Minimal sequence**:
  1. Limit 1. `auto_launch` calls `ask(A)` and gets Ok.
  2. `claim_auto_launch(A)` returns false because another pass or the user already claimed it.
  3. For 3 min, `ask(B)` gets `Hold::Slots { working: 1 }` with no node at all.
- **Deterministic test and ablation**: with the same gate double as F-ENGINE-1 and an `auto_launch` with a
  `test_support::Directory` store where `claim_auto_launch` returns false. After the pass, `snapshot.working` must
  be 0; today it is 1. For the ablation, add `not_started` in those three branches.
- **Expected fix and files**: every exit after an Ok `ask` that does not launch calls `not_started` (better, an RAII
  `Admitted` guard that does it in `Drop` unless confirmed). File: `auto_launch.rs`.

#### F-ENGINE-3 · The pause of a queued task lives in `admission.json`, apart from `launch_queue`: it can be lost, duplicated or stay forever
**Class**: CONFIRMED (the deterministic part); the part about a failure midway depends on a write failure ·
**Severity**: S2 (the launch is lost: the open task does not start by itself and does not show as paused) ·
**Probability**: "stays forever" is high every time a paused queued task is cancelled. "Lost or duplicated" is low:
the write of `admission.json` has to fail, for example with a full disk, a situation Alondra does live. ·
**Overlap**: none in the related-coverage notes or the open-issues list. New evidence. It is the same class of state
split between JSON and SQLite as F-STORE-4 (`closed-task-nodes.json`) and M-STORE-12.
**Status**: FIXED in `e7b898c30` (G4, #521), with the default decision: the pause is the domain fact `Task::paused_in_queue` (`PauseQueuedTask`, `ResumeQueuedTask`). The launch keeps its `launch_queue` row, so nothing moves between two stores; closing the task clears the fact; `queued_launches`, `still_waits`, the slot count, `live()` and `start_failures::facts` read it. A pause an older daemon kept in `admission.json` is re-queued and handed to the domain once. Tests: `domain-model` `queue_pause_tests::cancelling_a_task_paused_in_the_queue_ends_its_pause` (fails without the clear in `close_task`), `…::a_task_is_paused_in_the_queue_once_and_only_before_it_has_a_node`, `engine-admission` `admission::tests::a_queue_pause_an_older_daemon_kept_in_the_gates_file_becomes_the_domains`, and the updated `auto_launch` pause tests.
- **Invalid state/transition and broken invariant**: a task is in the queue **or** paused, never in both and never
  in neither; nothing stays paused for a finished task.
- **Evidence**:
  - `hold_queued`: first `store.dequeue_launch(task)` in SQLite (`crates/engine-admission/src/admission.rs::hold_queued`) and then `gate.save(&inner)`
    in JSON (`hold_queued`). `save` only logs the failure (`save_with`).
  - `release_queued`: first `enqueue_launch` (`release_queued`) and then `held.remove` and `save` (`save`).
  - Nobody else deletes `held` (search: only `release_queued`). `pass_at` does not filter `held` when launching
    rows of `launch_queue` (`queued_launches`, `queued_launches`); only `ask` looks at it (`ask`).
  - `live()` publishes each `held` as `LivePaused { reason: User }` without checking whether the task is still open
    (`live`). `start_failures::facts` marks `held: true` for the task (`crates/daemon-engine/src/start_failures.rs::facts`).
- **Minimal sequence**:
  1. Loss: the user pauses queued task T. `dequeue_launch` commits, `save` fails and the daemon restarts. T stays
     open, with no row and no `held`. No start takes it and it does not show as paused.
  2. Duplicate: the user resumes T. `enqueue_launch` commits, `save` fails and the daemon restarts. Now T has a row
     and `held`. `pass_at` launches it and it keeps showing as "paused by you" with the Resume button
     (`crates/views/src/pacing.rs::task_actions`) while it works.
  3. Forever: the user pauses T in the queue and then cancels it. `held[T]` stays in `admission.json` and in
     `LivePacing.paused` without limit.
- **Impact**: the launch is lost, or a task shows a wrong paused state, or a stale pause stays for a finished task.
- **Deterministic test and ablation**: a test in `engine-admission` with `test_support::Directory`.
  - For sequence 3: `hold_queued(T)`, cancel T in the domain, `pass_at`; `pauses().held` must not contain T. Today
    it does.
  - For sequences 1 and 2: make the gate's file not writable (a read-only directory inside the fixture) and check
    the invariant after `Admission::persisted_in`.
  - Ablation: remove the proposed cleanup.
- **Expected fix and files**: store the queue pause in SQLite, in the same transaction as the row (a `held_at`
  column in `launch_queue`) or as a domain fact. Meanwhile, `pass_at`/`lock_with` clean `held` of finished tasks and
  `queued_launches` excludes those in `held`.

#### F-ENGINE-4 · A turn with a granted slot loses its place in the queue after a restart
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: medium on every restart with turns granted and not yet
taken, for example while their host is being retaken. · **Overlap**: none in the related-coverage notes or the
open-issues list.
**Status**: FIXED in `e7b898c30` (G4, #521). `grant` keeps the turn's age in `Saved::granted` until its owner takes the slot; `settle_turns` gives it back to a turn that waits again after a restart. Test: `engine-admission` `admission::tests::a_turn_given_a_slot_keeps_its_place_in_the_queue_across_a_restart`, failing with the fix removed (it waited since the restart) and passing with the fix.
- **Invalid state/transition and broken invariant**: "The age lives in `admission.json`" (`docs/architecture/admission.md`);
  order by priority and age.
- **Evidence**:
  - `grant_turns` deletes `turn_waits[task]` and puts the task in `turns`, which is only in memory
    (`crates/engine-admission/src/admission.rs::grant_turns`). It is saved without the age (`save`/`save_with`, `may_take_turn`, `pass_at`).
  - After the restart, `turns` is empty and `settle_turns` does `turn_waits.entry(task).or_insert(now)`
    (`settle_turns`).
- **Minimal sequence**: T waits for a turn since t0. The gate grants it the slot at t1. The daemon restarts before
  the owner takes it. On return, T waits with `since = now` and ends up behind the tasks of its priority that had
  been waiting since t0 < t < now.
- **Impact**: wrong order in the queue after a restart.
- **Deterministic test and ablation**: with `Admission::persisted_in` and a fixture folder, grant a turn, create
  another `Admission` in the same folder and check that T's `since` in the snapshot is t0. Today it holds the new
  clock.
- **Expected fix and files**: `grant_turns` keeps the age in `Saved` (for example
  `granted: BTreeMap<TaskId, Millis>`) until `settle_turns` discards it.

#### F-ENGINE-5 · `task-states.md` describes a timer that no longer exists and omits the ones that do
**Class**: CONFIRMED · **Severity**: S3, documentation, but it confuses the audit of deadlines · **Probability**: not
applicable · **Overlap**: `opening_deadline` falls under the stalled-node recovery work (silence recovery). For that task
it is new that the deadline is not in the policy. the stalled-node recovery work (phase 3) removed `UNOWNED_TAKE_EVERY` and
`take_working_unowned`, and phase-4 removes the `ANSWER` deadline: the table in M-ENGINE timers changes with them,
and the "no timers" rule of those phases is the criterion to decide the rest. Issue #327 (Mermaid diagrams in the
architecture docs) touches `task-states.md`: fix the list of deadlines in the same change.
**Status**: still holds at `68770a298`, and #516 widened it. #516 removed the `ANSWER` deadline from
`obligation_policy` (before the stalled-node recovery work's phase 4 did) but did not touch `task-states.md`, which
still says three deadlines are acted on, `HandInput`, `Wake` and `Answer` (`docs/architecture/task-states.md`), and still gives
`Answer` a 10-minute deadline in its table (`docs/architecture/task-states.md`) and `STRANDED_AFTER` (`docs/architecture/task-states.md`). #541 changed `opening_deadline` into
the constant `OPENING_TIMEOUT` (120 s, `crates/engine-sdk/src/sdk_owner.rs::OPENING_TIMEOUT`); it is still outside the policy, so the
list of exceptions is unchanged.
- **Evidence**:
  - `docs/architecture/task-states.md` still describes `STRANDED_AFTER` (5 min, in `admission`). It was
    removed in `9abc65444` (#179, "Replace the stranded-task clock with an event") and there is no match in
    `crates/`.
  - At the same time, `docs/architecture/task-states.md` claims `obligation_policy` is the only place with deadlines, when at least
    `IN_FLIGHT`, `opening_deadline`, `RELAUNCH_WAITS`/`SILENT_HOSTS` and `UNKNOWN_RESET_WAIT_MS` (timers table
    above) decide transitions.
- **Expected fix and files**: update "Where the result differs from the plan" with the real list and decide, one by
  one, whether each deadline moves into `obligation_policy` or is documented as an exception.
- **Status: fixed** in #624 for the part not referred (checked at `b479c4f7c`: `task-states.md` still described
  `STRANDED_AFTER` and the `Answer` deadline, and claimed the policy was the only place with deadlines).
  `task-states.md` now says the policy holds `HandInput` and `Wake` (both enforced), that what the orchestrator owes
  has no deadline since #516, and lists every engine timer outside the policy with what it does and why it is not a
  deadline on what a task owes: `IN_FLIGHT` (memory estimate; a start keeps its slot until its node exists or its
  launch ends since #556), `OPENING_TIMEOUT` (owned by the stalled-node recovery work), `RELAUNCH_WAITS` and
  `SILENT_HOSTS` (a back-off and a count of ended hosts, not a time a step may take; the one rule there that opens a card), `UNOWNED_TAKE_EVERY` (a cadence, as decided, since removed by the stalled-node recovery work, phase 3), idle release,
  `UNKNOWN_RESET_WAIT_MS`, `TERMINATE_AFTER`, the closer's wait and `RETRY`, and the handoff I/O timeout.
  `STRANDED_AFTER` is gone from the doc (removed in #179).

#### F-ENGINE-12 · A retake in progress and the adoption of a model transition take the same host at once: a false "host lost" card, or two live `Owner`s for one agent (formerly H-ENGINE-1)
**Class**: CONFIRMED for the two branches described below (1 and 2). Branch 3 (the stale take ends the host that
the other one adopted) has one step not followed to the end, which is marked. · **Severity**: S2. A "host lost" card
appears while another owner works with the host, or there are two owners for the same agent. The store is not
corrupted: its generation fence rejects the stale owner's writes. · **Probability**: low. The user has to ask for a
model change while a retake of that task is already running: a user pause (`halt`), "Try again" on a host-lost card,
`wake_released`, or disk space coming back (`retake_waiting_for_space`). The window is the duration of `take_again`:
seconds. · **Overlap**: the Codex recovery work (phase 2) changes `take_host` in `sdk_owner.rs` (a continued host adopted with a
pending permit). It is the same function, but it does not deal with exclusion: the changes need coordination.
the stalled-node recovery work (phase 3) removed `take_working_unowned` and `UNOWNED_TAKE_EVERY`, which was another retake
path (this one already checks `unowned()`); it covers neither `take_again` nor `adopt_for_transition`.
the Bazel layers work (phase 5f) replaced `sdk_owner/worker.rs` with the `AgentProvider` port, not these functions. No open issue covers it. New evidence. The
`git log` of `sdk_owner.rs` and `provider_transition.rs` has no fixes for this.
**Status**: FIXED in #613. `adopt_for_transition` now takes the task's `TakeoverTurn`, checks `owned_now` inside
it and adds its owner before releasing it, so it never overlaps `take_again`, `take_over_unowned` or any other
takeover of the task: whichever runs second finds the host owned and does nothing. Test:
`sdk_owner::codex_tests::a_model_change_during_a_retake_waits_for_it_and_never_reads_the_host_as_lost` (a barrier
holds the retake right after it reserved its owner, the model change runs, the barrier opens). Without the fix,
on `e1d5ec2aa`, the change adopts the host and the retake fails with «the reservation issued no owner grant»: the
change took the retake's grant from the task's seals, the variant noted below as not followed, now seen. The
retake then gives the host up as lost (`lost()`, `host_losses_told`) while the change's owner works with it,
which is branch 1. The text below is the audit, kept as evidence. Earlier status: still holds at `3fc0370ea`. #505 changed only the
`Owner`'s stop, not how hosts are taken, so the exclusion gaps below are unchanged. New evidence from #505: the handoff gate belongs to each `Owner`
(M-ENGINE-4), so in branch 2 a close stops the first live `Owner` (`take_sdk_owner`, `crates/engine-sdk/src/sdk_owner.rs::take_sdk_owner`),
whose `Owner::end` waits only for its own handoffs and then asks the shared host to end (`host`) while the
second `Owner` may be handing it an input. That is the uncertain receipt #505 removed for the single-owner case,
and the task's end can again be refused with `UnresolvedDispatch` until a retry (not followed further than
`Owner::end`). Refreshed refs at `3fc0370ea` (old →
new): `prepare` → `TakeoverTurn`; `stale()` `stale` → `stale`, its uses `record_start`, `receive_permits`, `control`, `control`, `control` →
`control`, `control`, `dispatch`, `dispatch`, `dispatch`; `TakeoverTurn` in `take_again` `take_again` → `take_again`; `retake_with_policy`
`retake_with_policy` → `take_again`; `halt` `halt` → `halt`; `adopt_for_transition` `adopt_for_transition` → `adopt_for_transition`;
`owns_sdk_host` `owns_sdk_host` → `owns_sdk_host`; `add_sdk_owner` `add_sdk_owner` → `add_sdk_owner`; `take` `take` →
`take`; reservation `launch_admitted` → `take_host_into`; `adapter_state` `take_host_into` → `take_host_into`; `not_taken` → `lost()`
`not_taken` → `not_taken`; `host_ended` in `lost` `lost` → `lost`; paused `lost` →
`lost`; `RecordHostLost` `lost` → `lost`; `Found::Live` `end_and_claim_unowned_host` → `take_host_into`; `adopt_owner`
`take_host_into` → `take_host_into`; `take_host_into` → `take_host_into`; `add_sdk_owner(A)` in `take_again` `take_again` → `take_again`;
`ask_to_release_host` `ask_to_release_host` → `ask_to_release_host`; `end_holders` `take_host_into` → `take_host_into`; `seals.take`
`launch_admitted` → `take_host_into`; `after_owner_reserved` `after_owner_reserved` → `after_owner_reserved`; the domain rule of `RecordHostLost`
`crates/domain-rules/src/rules.rs::apply` → `apply`.
- **Invalid state/transition and broken invariant**: "Another takeover of the task waits for this one to end"
  (`crates/engine-sdk/src/sdk_owner.rs::TakeoverTurn`); at most one unfinished `Owner` per agent; the host-lost card only appears if no host carries
  the task.
- **What the store returns to the stale take** (what H-ENGINE-1 asked):
  - `owner.adopt` reads the current generation and does `reserve_owner(stamp, current)`
    (`crates/store-sqlite/src/owner.rs::adopt`). It is a CAS: `UPDATE … WHERE owner_generation = expected`; if no row
    changes, `Error::StaleOwner` (`crates/store/src/lib.rs::reserve_owner`). Both reservations run in transactions serialized by
    the store mutex, so both succeed: the first yields g+1 and the second g+2.
  - Every later read or write with the old grant goes through `fence_owner`, which requires the current
    `owner_generation` to equal the grant's, or returns `StaleOwner` (`crates/store/src/lib.rs::fence_owner`). `adapter_state`
    calls it first (`adapter_state`).
  - A stale owner's observations and dispatches give `StaleOwner`/`StalePermit`. The owner treats them as "no longer
    the store's" and goes on silently (`stale()`, `crates/engine-sdk/src/sdk_owner.rs::stale`, and the uses at `control`, `receive_permits`,
    `control`, `control`, `control`).
  - On the host, `attach` only accepts a generation greater than the stored one and closes the previous owner's
    socket (`agent-host/persistent-core.ts::attach`). A lower or equal generation is rejected ("Owner proof
    rejected", `attach`).
- **Why nothing excludes the two takes**:
  - `take_again` takes `TakeoverTurn` (`crates/engine-sdk/src/sdk_owner.rs::TakeoverTurn`) and looks at `holds_execution` only when the retake is
    launched (`retake_with_policy`, `retake_with_policy`; `halt`, `take_again`). It does not look again inside the turn.
    `retake_with_policy` refuses a task that is cancelled (`Task::cancelled`) or terminal before it reserves anything
    or starts a thread: an ended task has no host to take over, so no takeover of it fails and records a lost host.
  - `advance` in `Phase::Draining` with `Kind::Model` does not look at `being_retaken`. It only does for
    `Move|Refresh` (`crates/engine-sdk/src/provider_transition.rs::advance`). If `!owns_sdk_host(agent)`, it calls `adopt_for_transition`
    (`advance`), which goes to `take_host` without `TakeoverTurn` or `unowned()` (`crates/engine-sdk/src/sdk_owner.rs::unowned`).
  - `owns_sdk_host` only looks at `held` and `driven_by_hand` (`crates/engine-sdk/src/sdk_owner.rs::owns_sdk_host`). It does not look at
    `in_hand` or `retakes`, so a half-done retake does not count as an owner.
  - `add_sdk_owner` only discards **finished** `Owner`s of the same agent and keeps the live ones
    (`crates/engine-sdk/src/sdk_owner.rs::add_sdk_owner`).
- **Minimal sequence, branch 1: false host-lost card** (CONFIRMED):
  1. A retake A (`take_again` → `adopt` → `take` with `end_refused = true`, `take`) reserves g+1 (`launch_admitted`).
  2. The user changes the model. `provider_transition::pass` reaches `Draining` and `adopt_for_transition` (B)
     reserves g+2.
  3. A reads `adapter_state` with g+1: `StaleOwner` (`end_unowned_host`) → `Failed("reading the provider state")` →
     `not_taken` → `lost()` (`lost`).
  4. `lost()` sends `RecordHostLost` (`not_taken`), unless the task is paused (`not_taken`). The domain rule only
     checks the task and the reason (`crates/domain-rules/src/rules.rs::apply`): it does not know B carries the host.
     If B has not yet done `add_sdk_owner`, `lost()` also calls `host_ended(agent)` (`domain-model/src/rules.rs`), which revokes the
     agent's capability: this is the consequence described in H-ENGINE-8.
  5. B goes on: it adopts the host or relaunches it, and its `Owner` works with the host-lost card open.
  - If the two takes run the other way round (B reserves before A), A is the stale one and the user's transition
    ends in `abort()` (`crates/engine-sdk/src/provider_transition.rs::abort`), with a retake that did succeed.
- **Minimal sequence, branch 2: two live `Owner`s** (CONFIRMED):
  1. A reserves g+1 and reads `adapter_state` (`crates/engine-sdk/src/provider_transition.rs`) before B reserves.
  2. B reserves g+2 and reads `adapter_state`: both reads pass the fence at their time.
  3. Both find `Found::Live` (`crates/engine-sdk/src/provider_transition.rs`). A calls `adopt_owner` with g+1 (`crates/engine-sdk/src/provider_transition.rs`) and the host accepts it. Then B
     calls `adopt_owner` with g+2: the host accepts it and closes A's socket (`agent-host/persistent-core.ts::previous`).
  4. With no dispatches or controls to reconcile (normal with the node idle), neither writes to the store before
     returning (`agent-host/persistent-core.ts`: `receive_permits`, `sealed` and `unopened` only read or move permits in memory). Both
     return `Ok(Some(driver))`.
  5. `take_again` does `add_sdk_owner(A)` (`agent-host/persistent-core.ts`) and the transition does `add_sdk_owner(B)`
     (`crates/engine-sdk/src/provider_transition.rs::advance`, `advance`). Two unfinished `Owner`s for the same agent remain in `held`.
     `ask_to_release_host` and `owns_sdk_host` only see the first (`crates/engine-sdk/src/sdk_owner.rs::ask_to_release_host`).
  - After that, A sees its socket closed. What its loop does then (replace the host with a new reservation, which in
    turn would close B's socket, or end in `lost()` after `SILENT_HOSTS`) was **not followed**.
- **Branch 3: the stale take ends the other's host** (step not checked):
  - Like branch 2, but B attaches before A. The host rejects A's g+1 (`agent-host/persistent-core.ts::attach`). If `adopt_owner`
    returns `Err` when the socket closes (not followed inside `crates/provider-host/src/adapter.rs::connect`, `connect`), A has
    `end_refused = true` and does `end_holders` on the host's folder (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`). That ends the host B
    has just adopted, and A retries with a g+3 reservation.
- **Variant inside the same race** (not followed): the grants come out of `domain.seals`, which is a per-task queue.
  A does `seals.take(&task)` after its commit (`host_started`). If B's commit enters between the two, A can end up with
  B's grant and B with none ("the reservation issued no owner grant").
- **Impact**: a false host-lost card while a host works, an aborted user transition, or two owners for one agent.
- **Deterministic test and ablation**: an engine scenario with `engine-doubles::agent_host` and the existing barrier
  `after_owner_reserved` (`crates/engine-sdk/src/sdk_owner.rs::after_owner_reserved`).
  - Branch 1: hold A at the barrier, advance the transition until B reserves, release A. Only one `Owner` must
    remain and no host-lost card. Today the card appears.
  - Branch 2: another barrier is needed, after `adapter_state`. With it, hold A, let B reserve and attach, release
    A. Only one live `Owner` must remain. Today there are two.
  - Ablation: remove the fix (taking `TakeoverTurn` in `adopt_for_transition`) and see both fail.
- **Expected fix and files**:
  - every take (`adopt_for_transition`, `account_move::finish`) goes through
    `TakeoverTurn` and, inside it, checks `owned_now` and `holds_execution` again;
  - `advance` for `Kind::Model` respects `being_retaken`, like `Move|Refresh`;
  - `owns_sdk_host` (or a variant for the takes) counts `in_hand` and `retakes`;
  - `add_sdk_owner` rejects a second live `Owner` for the same agent;
  - files: `engine-sdk/src/sdk_owner.rs`, `engine-sdk/src/provider_transition.rs`.

#### F-ENGINE-6 · The watch advances the disk incident on every look, not on every sample: with watched volumes any domain change restarts the recovery (and without them one sample counts twice)
**Class**: CONFIRMED · **Severity**: S2. Tasks keep "waiting for disk" with the disk already recovered, and launches
are refused with "The disk is nearly full". It recovers by itself only when the domain stays quiet for about 10-20 s.
Without volumes: S3, because protection against an isolated spike is lost. · **Probability**: medium once there is a
disk incident (the tests cite real incidents of 7, 27 and 30 October and 9 November) and a watched or learned volume
(the tests' build cache volume). With working nodes the domain changes every few seconds; turns continue during the
incident because they only need a slot. · **Overlap**: none in the related-coverage notes or the open-issues list.
New evidence. No fixes in `git log`.
**Status**: FIXED in `e7b898c30` (G4, #521). With the user's decision of 2026-11-23 no other volume is watched, so the variant with volumes is gone; `pace` returns whether the sample was new and `step_with_disk_measurement` moves `healthy` only on a new one. Test: `engine-admission` `machine_watch::tests::a_second_look_at_the_same_sample_moves_no_recovery`, failing with the fix removed (the second look closed the incident) and passing with the fix.
- **Invalid state/transition and broken invariant**:
  - "Measurements in a row past the recovery line that end an incident: one alone may be a blip"
    (`crates/engine-admission/src/machine_watch.rs::HEALTHY_SAMPLES`);
  - the incident reflects the measured disk.
- **Evidence**:
  1. The `watch` loop looks again on every domain revision and on `changed`, not only by clock (`watch`).
     `sample()` returns the last published `Machine`, which only changes every 10 s
     (`crates/engine-ports/src/machine.rs::sample_loop`).
  2. `look` sets `volume_readings_fresh = false` at the start (`crates/engine-ports/src/machine.rs`) and calls `pace` (`crates/engine-ports/src/machine.rs`).
  3. `pace` deduplicates the repeated sample and returns before `measure_volumes` (`crates/engine-ports/src/machine.rs`, with `sample()` at
     `crates/engine-ports/src/machine.rs`). `volume_readings_fresh` stays false.
  4. With non-empty `volumes` or `build_volumes`, `measured_volumes` is false and so is `measured_boot_disk`
     (`crates/engine-ports/src/machine.rs`).
  5. `step_with_disk_measurement` with a disk incident and `!measured_disk` sets `healthy = 0` (`crates/engine-ports/src/machine.rs`).
     `set_incident_on` saves it (`crates/engine-ports/src/machine.rs`).
  6. Without volumes, `measured_boot_disk` is true, and the same healthy sample adds `healthy + 1` again (`crates/engine-ports/src/machine.rs`).
     At 2 it closes (`crates/engine-ports/src/machine.rs`).
  7. While it stays open:
     - `disk_room_for` returns `Some(Room)` because of `carded` (`crates/engine-ports/src/machine.rs`): the gate holds starts and returns;
     - `refuse_launch_on` refuses because of `disk_low()` (`crates/engine-ports/src/machine.rs`);
     - `domain_schedule_runner` pauses (`crates/engine-ports/src/machine.rs`, `crates/engine-ports/src/machine.rs`);
     - `retake_waiting_for_space` does not fire (`crates/engine-ports/src/machine.rs`, `crates/engine-ports/src/machine.rs`).
- **Minimal sequence** (with a learned volume):
  1. Disk incident open. Sample S1 (`at = t`) arrives with the disk above the recovery line and the volume read:
     `healthy = 1`.
  2. A working node records a fact and the domain changes: a new look with S1, `healthy = 0`.
  3. Healthy sample S2: `healthy = 1`. Another domain change: `healthy = 0`. And so on while there is activity.
  - **Interleaving**: one `cards.changed()` between two gauge publications is enough. It also happens without
    activity, through the drift between two 10 s loops plus work: the watch looks twice between two samples when its
    work takes less than the probe. And the look itself causes revisions (`hold_for_disk` → `hold_back`).
  - **Variant without volumes**: the open incident receives healthy S1, with `healthy = 1`; a domain change repeats
    the look with S1 and `healthy = 2` closes the incident with a single measurement.
- **Impact**: tasks stay held on a recovered disk; or an incident closes on a single measurement.
- **Deterministic test and ablation**: a unit test in `engine-admission/src/machine_watch.rs` with `world()` and
  given volumes (`give_volumes`), no real clock.
  - Variant with a volume: open with `look(Machine{at: SAMPLE, ..machine(GB, 60)})`, learn the volume as in
    `learned_volume_cached_space_cannot_complete_incident_recovery` (`crates/engine-admission/src/machine_watch.rs`) and give the volume a healthy
    reading.
    1. `look(at: 2*SAMPLE, healthy)` ⇒ `healthy == 1`.
    2. `look(at: 2*SAMPLE, healthy)` again: today `healthy == 0`; expected 1.
    3. `look(at: 3*SAMPLE, healthy)` ⇒ expected `incident().is_none()`; today it is still open.
  - Variant without volumes: `look(SAMPLE, low)`, `look(2S, healthy)`, `look(2S, healthy)` ⇒ expected to stay open
    with `healthy == 1`; today it closes.
  - Ablation: with the fix (do not advance the incident if `machine.at == previous sampled_at`), removing that guard
    makes both assertions fail.
- **Expected fix and files**:
  - `look` distinguishes "new sample" from "new look at the same sample": on the second it does not touch `healthy`
    or the freshness of the volumes, and it keeps processing `waiters`, suspension, `fixed` and `hold_for_disk`;
  - one option is for `pace` to return whether the sample was new and pass it to `step_with_disk_measurement`;
  - keep the `healthy` reset only for really failed readings, as the test at `crates/engine-admission/src/machine_watch.rs` fixes;
  - file: `machine_watch.rs` (`look`, `pace`, `step_with_disk_measurement`).

#### F-ENGINE-7 · The stretches of build volumes do not survive a restart: working nodes then reserve at most 1 GB there
**Class**: CONFIRMED · **Severity**: S2: the gate admits too much on a build volume and builds fail for lack of
space. Recoverable. · **Probability**: medium to low. It needs a learned volume, several nodes mid-build and a daemon
restart (every published release restarts the daemon). · **Overlap**: none known. New evidence.
**Status**: NO LONGER APPLIES since `e7b898c30` (G4, #521). The user decided on 2026-11-23 that Alondra watches only the Mac's own disk: build volumes, their stretches and their reservations are removed, so there is nothing left to lose on a restart. The Mac disk's stretches are saved as before (`what_each_project_takes_and_what_a_node_at_work_took_are_kept_across_a_restart`).
- **Invalid state/transition and broken invariant**:
  - "what they reserve covers what they may still take" (`crates/engine-admission/src/disk_peaks.rs`);
  - "The stretches running and the latest reading are kept across a restart, so a node at work goes on from what it
    took" (`crates/engine-admission/src/disk_peaks.rs`), with "Another volume builds write to is measured the same way" (`crates/engine-admission/src/disk_peaks.rs`).
- **Evidence**:
  1. `stretches` (Mac disk) is saved (`crates/engine-admission/src/machine_watch.rs::Record`); `volume_stretches` has `#[serde(skip)]`
     (`Record`). `build_volumes`, by contrast, is saved (`Record`).
  2. After a restart, the first `measure_volumes` creates an empty `Ledger` (`crates/engine-admission/src/machine_watch.rs`). `sample` finds it without
     `usable` and puts every working task in with `whole = false` (`crates/engine-admission/src/disk_peaks.rs::sample_excluding`).
  3. `reserved` of a non-whole stretch gives `estimate.min(UNSEEN_START_BYTES) - used`, with `UNSEEN_START_BYTES` =
     1 GB (`crates/engine-admission/src/disk_peaks.rs::reserved`, `UNSEEN_START_BYTES`). `volume_short` uses that value for every working task
     (`crates/engine-admission/src/machine_watch.rs`).
  4. The same happens when the volume briefly disappears from the mount table: `volume_stretches.retain` discards
     its ledger (`crates/engine-admission/src/machine_watch.rs`), without saving the peaks of the stretches in progress.
- **Minimal sequence**:
  1. Learned volume with an estimate of 15 GB per node and 50 GB free. Three nodes have just started building
     (`used` ≈ 0): they reserve 45 GB and the gate does not admit a fourth.
  2. Daemon restart (self-update).
  3. First look: the three now reserve 1 GB each; needed is 3 + 15 + 5 = 23 GB < 50.
  4. The gate admits the fourth and the fifth; the builds fill the volume.
- **Impact**: over-admission on a build volume; builds fail without space.
- **Deterministic test and ablation**: unit test in `machine_watch.rs`.
  1. `MachineWatch::persisted_in(home, Disks double)`, seed `build_volumes[mount]` with `seed("app", &[15*GB; 3])`,
     `give_volumes([(mount, space(50*GB))])`.
  2. `measure_volumes(&working(t1,t2,t3), 0)` and again at 1 with the same reading.
  3. Check `disk_room(&working(..), Some("app"), 1).is_some()`.
  4. Reopen with `persisted_in`, give the same reading and `measure_volumes(&working(..), 2)`.
  5. Expected `disk_room(..).is_some()` (they still reserve 45 GB); today it is `None`.
  - Ablation: save the ledger (remove the `skip`) and revert it.
- **Expected fix and files**:
  - save `volume_stretches` with the volume's identity (for example `f_fsid` or the volume UUID, so as not to split
    the jump of another disk mounted at the same path) and discard it only if it changes;
  - when an unmount is confirmed, close the stretches with their peak instead of dropping them;
  - files: `machine_watch.rs` (`Record`, `measure_volumes`) and maybe the `Disk` port (volume identity).

#### F-ENGINE-8 · `own_worktree` does not delete the worktree of a task that ended while starting: the domain command rejects it before reaching that branch
**Class**: CONFIRMED. The deterministic part is `own_worktree` on an already finished task. The precondition is that
**Status**: FIXED in group G1 (PR #548). `own_worktree` reads whether the task ended after trying to record the worktree, and an ended task's worktree is released at once with `task_not_active` instead of `storage_unavailable` (`crates/engine-kernel-api/src/launches.rs`). Test: `a_worktree_made_for_a_task_cancelled_while_it_started_goes_at_once` (`//crates/engine-sdk:engine_sdk_engine_test`). Ablation: with `own_worktree` as on `main` it fails with `storage_unavailable` and the worktree stays; restored, it passes.
the task ends (for example the user cancels it) during `isolate` or `reopen`, which can take a while (git worktree,
fetch). · **Severity**: S3: an orphan worktree on disk until the next daemon start, and a misleading error
(`storage_unavailable`). · **Probability**: low. · **Overlap**: none. New evidence.
- **Invalid state/transition and broken invariant**: "A task that ended while the worktree was being made already had
  its close, so the worktree goes at once, unless it holds work not saved" (`crates/engine-kernel-api/src/launches.rs::own_worktree`).
- **Evidence**:
  1. `own_worktree` first calls `domain.set_task_worktree` (`crates/engine-kernel-api/src/launches.rs::own_worktree`).
  2. `set_task_worktree` writes the store row and then runs `Command::RecordTaskWorktree`
     (`crates/engine-kernel-api/src/domain_runtime.rs::set_task_worktree`).
  3. `RecordTaskWorktree` rejects a finished task with `task_not_active` (`crates/domain-rules/src/rules.rs::apply`).
  4. `own_worktree` turns that error into `storage_unavailable` and returns with `?` (`crates/engine-kernel-api/src/launches.rs::own_worktree`). It never
     reads the state nor reaches `release_recorded_worktree` (`own_worktree`). That branch is only reached if the task ends
     in the instant between the command commit and `domain.state()`.
  5. The cancellation close (`release_cancelled`, `crates/engine-worktrees/src/cancelled_worktrees.rs` then) reads
     `task_worktree` on cancel. If it ran before the direct write, it did not see it. The startup sweep (`sweep`,
     `sweep`) picks it up on the next start, and only for `Cancelled` tasks.
- **Minimal sequence**:
  1. T's launch starts and `isolate` begins.
  2. The user cancels T: its close finds no worktree.
  3. `isolate` ends and `own_worktree` fails with "could not record that T works in DIR: Task T has ended".
  4. The worktree stays on disk until the next start.
- **Impact**: an orphan worktree and a misleading error.
- **Deterministic test and ablation**: an engine test with the `Worktrees` double, whose `chosen` gives a directory
  with `.git` as a file. Create the task, cancel it and call `own_worktree(domain, task, Workplace::Made(dir))`.
  - Expected: `Err(task_not_active)` and a `release_recorded_worktree` call recorded in the double.
  - Today: `Err(storage_unavailable)` and no release.
  - Ablation: with the fix, put the original call back.
- **Expected fix and files**: read whether the task ended before recording, or treat `task_not_active` from
  `set_task_worktree` as "ended while starting" and release the worktree. File: `launches.rs`.

#### F-ENGINE-9 · A volume that is not a build volume can stay learned forever and hold every start and the turns
**Class**: CONFIRMED. The path is read in full; the trigger depends on how the user uses their disks. ·
**Severity**: S2: the gate waits for disk because of someone else's disk and there is no way out inside Alondra. It
is solved by unmounting or freeing that disk. · **Probability**: low. It takes copying to a local external disk, while
k nodes work, at least k GB (the split is equal), and that disk being nearly full. · **Overlap**: none. The test at
`crates/engine-kernel-api/src/launches.rs` documents only the case "filled without working nodes".
**Status**: NO LONGER APPLIES since `e7b898c30` (G4, #521). The user decided on 2026-11-23 that Alondra learns no build volume: `measure_volumes`, `build_volumes`, `volumes`, the candidates and the `Disk` port's mount table are removed, and the fields an older daemon saved are ignored. No volume other than the Mac's own disk can hold a start or a turn.
- **Invalid state/transition and broken invariant**: a volume no build writes to, in the Learned state of
  M-ENGINE-15, with no exit transition.
- **Evidence**:
  1. Candidates are the local volumes, writable and visible in Finder (`crates/system/src/disk.rs`, `mounted`).
  2. While there are working nodes, whatever the candidate's used space grows by is split among their stretches
     (`crates/engine-admission/src/machine_watch.rs`; `crates/engine-admission/src/disk_peaks.rs::share`).
  3. With a stretch ≥ 1 GB, the volume goes into `build_volumes` and `volumes` and is saved
     (`crates/engine-admission/src/machine_watch.rs`). No path removes it afterwards.
  4. From then on:
     - `volume_short` demands on that volume the nodes' reservations + the estimate of the next one (≥ 1 GB) + 5 GB
       (`crates/engine-admission/src/machine_watch.rs`);
     - `tightest_on` counts it for the disk incident (`volumes()`, `crates/engine-admission/src/machine_watch.rs`; `look`, `look`);
     - if it falls under the floor, `hold_for_disk` holds the next turn of every node but one (`look`;
       `crates/engine-admission/src/admission.rs::hold_for_disk`).
- **Minimal sequence**:
  1. With one node building, the user copies 2 GB of photos to an external disk with 6 GB free.
  2. The disk becomes learned.
  3. Every start needs ≥ 1 + 1 + 5 GB there: `Hold::Disk` while the disk stays mounted. And if it drops below 5 GB,
     an incident opens.
- **Impact**: starts and turns held for a disk that Alondra does not use.
- **Deterministic test and ablation**: a unit test with `give_volumes`.
  1. A candidate with a working stretch and 1 GB growth in used space: `build_volumes.contains_key(mount)`.
  2. With the disk at 6 GB free, `disk_room(..).is_some()` forever, also after many samples without nodes and after
     reopening.
  - It pins the current behaviour. The fix makes it expire.
- **Expected fix and files**: depends on a product decision. For example, a learned volume expires if it receives no
  writes in N stretches, or learning requires that the growth comes from the nodes' processes and not from the
  volume's total.

#### F-ENGINE-10 · `disk_room_for` decides "the next one goes alone" with a `disk_working` that `pace` can empty mid-call
**Class**: CONFIRMED, by interleaving between threads. There is no seam to reproduce it without a barrier. ·
**Severity**: S3. A start is admitted without counting its own estimate; the floor (`hold_for_disk`) remains as a
backstop. · **Probability**: very low. The window is microseconds, once per sample. · **Overlap**: none.
**Status**: FIXED in `e7b898c30` (G4, #521) as a structural fix, which the finding allowed: `disk_room_for` and `disk_detail_for` read the reservations (`Record::reserved`) and decide `alone` under one lock, so a sample can no longer clear `disk_working` between the steps. There is no interleaving left for a test to reproduce; `the_head_alone_needs_only_the_line_of_the_disk` and `the_head_excludes_forecasts_but_not_earlier_grants` pin the result.
- **Invalid state/transition and broken invariant**: "The gate's head needs only a disk's line when nothing else
  reserves that disk" (`crates/engine-admission/src/machine_watch.rs::disk_room_for`).
- **Evidence**:
  1. `disk_room_for` takes the lock three times:
     - puts the `working` into `disk_working` (`disk_room_for`);
     - computes `reserved` in `disk_reserved_for`, which takes it again (`disk_room_for`, `crates/engine-admission/src/machine_watch.rs`);
     - takes it a third time and computes
       `alone = head.is_some() && disk_grants.is_empty() && disk_working.keys().all(== head)` (`disk_room_for`).
  2. `measure_peaks`, in the `look` thread, empties `disk_working` and `disk_grants` (`measure_peaks`).
  3. The gate's snapshot calls `disk_room_for` from another thread (`crates/engine-admission/src/admission.rs::snapshot_locked`), with `reserving` without
     the head (`snapshot_locked`).
- **Minimal sequence (interleaving)**:
  1. The gate, in step 1, inserts t2's `working`.
  2. `look` → `measure_peaks` empties the map.
  3. The gate, in step 3, sees `disk_working` empty: `alone = true`, the estimate is 0 and what is needed stays at
     `reserved` + 5 GB. The correct value is `reserved` + estimate + 5 GB.
- **Impact**: a start is admitted without its own estimate.
- **Deterministic test and ablation**: refactor to compute everything under a single lock and derive `alone` from
  `working`. The unit test pins that `disk_room_for(&{t2}, p, Some(t1))` with an empty `disk_working` requires the
  estimate. Today it passes because of the reinsertion in step 1, so the ablation needs a test seam between steps 1
  and 3 (a `#[cfg(test)]` `Barrier`), or it is accepted as a structural fix.
- **Expected fix and files**: one critical section in `disk_room_for` (and `disk_detail_for`), and `alone` computed
  from `working` + grants. File: `machine_watch.rs`.

#### F-ENGINE-11 · Two states of the hook transport are unreachable and their documentation describes behaviour that does not exist
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: always (it is dead code), cosmetic impact · **Overlap**: no
task or issue. `git log -S "problem-undelivered"` shows that id was born in `7c017f4f6` and `89c327ce0` (2026-10-09).
The withdrawal branch survived the change that stopped raising the card. New evidence.
- **Invalid state/transition and broken invariant**: the declared model ("user messages to a session in its terminal
  are delivered at its next Stop"; "on reaching the cap, the node's last words go in a card for the user") is
  implemented by nobody; the orchestrator reads a counter that can never be greater than 0.
- **Evidence**:
  1. `DomainRuntime.held` is documented as "User messages for sessions in the user's own terminal, handed at their
     next Stop hook" (`crates/engine-kernel/src/domain_runtime.rs::DomainRuntime`) and is created empty (`open_observed`).
  2. Its only production consumer is `take_held` (`crates/daemon-engine/src/domain_messages.rs`), called on Stop
     (`crates/daemon-engine/src/domain_transport.rs`), and the orchestrator's read `messages_held_for_turn_end`
     (`crates/daemon-engine/src/domain_orchestrator_reads.rs::node`).
  3. There is no writer outside tests: the only insertions are `crates/daemon-engine/src/domain_transport.rs`, `crates/daemon-engine/src/domain_transport.rs` and
     `crates/daemon-engine/src/domain_orchestrator_reads/tests.rs::a_node_is_found_by_name_or_id_with_its_questions_results_and_undelivered_messages`. The Stop branch that returns `additionalContext` is unreachable.
  4. In `hold_back`, the `blocks > STOP_BLOCKS` branch that withdraws `problem-undelivered-{task}-{marker}`
     (`crates/daemon-engine/src/domain_transport.rs`) cannot happen: the counter's only writer is `set_stop_blocks(blocks + 1)`
     (`undelivered_task`), which only runs with `blocks < STOP_BLOCKS` (`undelivered_task`), so the stored value is at most 3. And nobody
     raises a card with that id: the only use of `undelivered_problem_id` is that withdrawal (`undelivered_task`, `crates/daemon-engine/src/domain_transport.rs`).
  5. The comment of `STOP_BLOCKS` says the node "may stop, and its last words reach the user" (`STOP_BLOCKS`). What
     really happens at the cap is that `crates/daemon-engine/src/start_failures.rs::facts` reads `NodeFact::Stopped { sent_back: false }` and
     the case goes to the orchestrator (`Answer` obligation), not to a user card.
- **Minimal sequence**: not applicable (it is a state that cannot be reached). Any Stop of a bg node reaches
  `take_held`, which returns empty.
- **Impact**: none for the user today. It is a maintenance risk: a reader (or an auditing node) takes as real a
  message delivery that does not exist, and the orchestrator sees a field that reports nothing.
- **Deterministic test and ablation**: a `daemon-engine` test over `wiring::open` of a `test_support::Directory`.
  Run all the production paths that write messages for a session the user drives (`keep_for_task` with that session's
  task) and check that `domain.held` stays empty. Today it passes, and that is exactly what the finding shows. Better
  as an architecture test: delete `held` and everything compiles except the three cited tests. There is no ablation
  to do.
- **Expected fix and files**: remove `held`, `take_held`, the Stop branch, the field `messages_held_for_turn_end` and
  the `blocks > STOP_BLOCKS` branch with `undelivered_problem_id`; fix the comment of `STOP_BLOCKS` so it says where
  the case goes (orchestrator). Files: `engine-kernel/src/domain_runtime.rs`,
  `daemon-engine/src/{domain_messages,domain_transport,domain_orchestrator_reads}.rs`. The other option is to decide
  that the held delivery must exist and write it.
- **Status: fixed** in #624, commit `dfcca016a` (still held at `b479c4f7c`). Removed: `DomainRuntime.held` and the `held()` method of
  the `Runtime` port and its doubles, `take_held` and the Stop branch that returned `additionalContext`, the
  orchestrator read's `messages_held_for_turn_end` (and its display in `alondra mcp`), the `blocks > STOP_BLOCKS`
  withdrawal and `undelivered_problem_id`. The comments of `STOP_BLOCKS` and `hold_back` now say the capped node is a
  case for the orchestrator. The test that wrote into `held` by hand (`a_held_user_message_reaches_the_next_stop_hook_once`)
  went with it. No ablation applies: the removed branches could not run, which the build proves (nothing outside tests
  wrote `held`).

### Hypotheses

#### H-ENGINE-1 · Closed: confirmed as F-ENGINE-12
Two concurrent takes of the same host (a retake in progress and the adoption of a model transition). The question
"what does the store return to the stale take" and the sequences are answered in F-ENGINE-12.

#### H-ENGINE-2 · Double count of a slot: an admitted return plus a granted turn for the same task
**Severity if confirmed**: S3 (capacity is underused for a few seconds). **Overlap**: none in the related-coverage
notes or the open-issues list.
- **Path**:
  1. `pass_at` admits `Key::Resume(s)`: `resume_locked` → `hand_pauses` → `Resumed` in the domain.
  2. The domain change wakes another pass **before** the owner calls `may_take_turn`.
  3. `grant_turns` puts T in `turns` (`crates/engine-admission/src/admission.rs::grant_turns`).
  4. `snapshot_locked` counts T in `in_flight` (Resume not `at_work` and not busy, `snapshot_locked`) **and** in
     `turning` (`snapshot_locked`).
  5. When the owner arrives, `take_granted` wins over `carries_slot_over` (`carries_slot_over`), so the return never becomes
     `at_work` and the double count lasts until the turn starts.
- **Missing to confirm**: that after `Resumed` of an SDK node the lifecycle ends up with `input_starts_turn()`
  (`crates/domain/src/lifecycle.rs::input_starts_turn`, which requires `resource == Available` and `InputPending`) in the case of a
  host replaced by `halt` or released.
- **Proposed test**: a test in `engine-admission` with a fixture domain. User pause, `resume_now`, `pass_at` twice
  and, before `may_take_turn`, check `snapshot.working`.

#### H-ENGINE-3 · The user's "Resume" is lost if the domain rejects `Resumed`
**Severity if confirmed**: S3 (the user can press again, because the card is still open). **Overlap**: none in the
related-coverage notes or the open-issues list.
- **Path**:
  1. `resume_locked` deletes `resumed[session]` and the internal pause (`crates/engine-admission/src/admission.rs::resume_locked`).
  2. `admit` counts the return.
  3. `hand_pauses` sends `Resumed`. If the domain rejects it, it is recorded in `refused` (`refused`) and the pause
     stays in the domain.
  4. As it is `ByUser`, `returns()` gives false forever (`crates/engine-ports/src/admission.rs::returns`).
  5. `PauseResume` already answered "The paused node resumes now." (`crates/daemon-engine/src/gate.rs::carries_out`).
- **Missing to confirm**: a reachable rejection of `Resumed` on a user pause (`not_paused` does not apply because
  there is a pause; it would have to be seen in `end_of_pause`/`decide`, `crates/domain-rules/src/node_machine.rs::move_node`, `crates/domain-model/src/node_machine.rs::end_of_pause`).

#### H-ENGINE-4 · A `--bg` → SDK handover whose task already ended is retried forever, and each attempt wakes the next
**Status: moot**. The handover went with `claude --bg` (M-ENGINE-16).

#### H-ENGINE-5 · A watched volume that stays mounted but cannot be measured blocks launches and incident recovery forever
**Severity if confirmed**: not stated in the report. **Overlap**: none stated.
- **What is known**: if `space()` fails (`statvfs` with an I/O error on a failing disk) or the double check of
  `mount_point` does not match (`crates/engine-admission/src/machine_watch.rs`):
  - the volume is missing from `spaces` and `volume_readings_fresh` is false on every look (`crates/engine-admission/src/machine_watch.rs`);
  - `refuse_launch_on` refuses every launch (`crates/engine-admission/src/machine_watch.rs`);
  - `volume_short` holds with `free: 0` (`crates/engine-admission/src/machine_watch.rs`);
  - an open disk incident never recovers (`step_with_disk_measurement`).
  This agrees with `admission.md` ("waits for a valid reading"), but there is no card (incidents no longer open
  any) and no way out for the user except unmounting.
- **Missing to confirm**: under which real conditions `statvfs` or `getattrlist` fail on a present local mount. With
  a hung network mount, `statvfs` may **block** instead of failing, and would stop the whole `watch` loop, because
  `look` runs in `spawn_blocking` and is awaited (`watch`).

#### H-ENGINE-6 · After a daemon restart, a `--bg` node that has not reconnected yet is not a "node", and its plan or question falls to the terminal
**Status: moot**. The mod, `node hold` and `domain_holds::post` went with the bg path on 2026-12-08 (M-ENGINE-26);
what follows describes it as it was audited.
**Severity if confirmed**: S2 (a task stopped on a terminal question nobody reads, or a plan approved by another plan
hook on the machine). **Probability**: low: only `--bg` sessions of an earlier release remain. **Overlap**: none.
- **Path**:
  1. `Reports` lives only in memory (`crates/engine-live/src/node_reports.rs::Reports`). After the restart, `is_node(session)` is false until
     a `session.start` or a `node_connect` arrives (`is_node`).
  2. The mod retries the connection with doubling wait up to 30 s, and only returns to 1 s on receiving `connected`
     (`plugin/hooks/register.ts`, `pending`, `pending`). The window lasts up to 30 s after the daemon is back.
  3. An `ExitPlanMode` or an `AskUserQuestion` in that window calls `node hold` → `post(…, is_node = false)` →
     `Posted::NotHeld` (`crates/daemon-engine/src/domain_holds.rs`) → `{"held": false}` (`crates/daemon-engine/src/domain_transport.rs`) → the mod goes on
     with Claude Code's normal flow (`plugin/hooks/register.ts`, `plugin/hooks/register.ts`). This contradicts the comment at
     `crates/daemon-engine/src/domain_holds.rs` ("a node's plan never falls through to the other plan hooks"). Also, in that window a
     permission of a cancelled task is not denied.
- **Missing to confirm**: what Claude Code `--bg` does with an `ExitPlanMode`/`AskUserQuestion` without an answer from
  the plugin (asks in the terminal or denies by itself), and whether `job.phase == Blocked`
  (read by `stopped_without_delivering`, since removed) ended up sending the node back.
- **Proposed test**: a `daemon-engine` test with `fixtures::node_with_task`, without a prior `connect` (equivalent to
  a freshly opened daemon) and a `node_hold` of kind `plan`. Today it answers `held: false`; the right answer is
  `held` or `Denied`. Ablation: decide `background` by "the agent is the node of an open task", taken from the domain
  and not from `Reports`.
- **Probable fix**: in `node_hold`/`hold_elicitation`, deduce "is a node" from the domain (agent assigned to an open
  task) when `Reports` does not know yet. Or remove the whole bg path if it is confirmed that no `--bg` sessions
  remain.
- **Status: moot**. The whole bg path was removed by the user's decision of 2026-12-08 (M-ENGINE-26).

#### H-ENGINE-7 · Codex leaves "in progress" calls of an already finished turn and shows them as the next turn's tool
**Severity if confirmed**: S3 (row text). **Overlap**: none stated.
- **Path**: `turn/completed` records the end of the turn and moves the open `exec_command`s to the background, but
  does **not** empty `readings.calls` (`crates/engine-live/src/codex_live.rs::observe`). In the next turn, the first `item/started` sets
  `session.tool = readings.calls.values().next()` (`observe`), which is the lowest id of the `BTreeMap`: it can be an old
  call that never received its `item/completed`. With 64 such calls no new one fits (`observe`). Only the end of the host
  clears them (`ended`).
- **Missing to confirm**: that the Codex app-server can close a turn (especially `interrupted`) without an
  `item/completed` for each open `mcpToolCall`/`fileChange`/`commandExecution`.
- **Proposed test**: a pure `engine-live` test with `Reports::apply_codex`. Do `threadReady`, `turn/started` T1,
  `item/started` of an `mcpToolCall` with id `a`, `turn/completed` T1 `interrupted`, `turn/started` T2 and
  `item/started` of a `commandExecution` with id `b`. Today `session.tool` is `a`; it should be `b`. Ablation: empty
  `calls` on `turn/completed`, except the `exec_command`s that move to the background.
- **Probable fix**: on `turn/completed`, remove from `calls` everything that does not move to the background, and pick
  the displayed tool by most recent `since`, not by id.
- **Variant in Claude SDK** (same root, a single `tool` slot): with parallel calls, if the result of the last arrives
  before that of another, `tool` is left empty while the other goes on (`crates/engine-live/src/node_reports.rs::record`,
  `crates/engine-live/src/sdk_live.rs::answered`). It is not known whether the SDK emits each `tool_result` in its own `user` message and in
  arrival order.

#### H-ENGINE-8 · Revoking "the agent's capability" instead of "the one this host had" can leave a host that has just started without a credential
**Severity if confirmed**: S2 (the new node gets `forbidden` on all its Alondra tools, so it can neither ask nor
deliver). **Overlap**: H-ENGINE-1 / F-ENGINE-12. What is here is a new consequence of that race.
- **Why it is possible**: the same `AgentId` (the session) is reused between a task's hosts, and `bind_agent` issues a
  new capability for that agent (`crates/engine-kernel/src/domain_runtime.rs::bind_agent_in_registry`). `host_ended`, which calls `lost()` if
  `!owns_sdk_host(agent)` (`crates/engine-sdk/src/sdk_owner.rs::lost`), and `Unadmitted::drop` (`drop`) revoke **by agent**
  (`revoke_agent`, `crates/engine-kernel/src/domain_runtime.rs::revoke_agent`), not by digest like `EndedCapability` (`crates/engine-sdk/src/sdk_owner.rs::EndedCapability`).
  - Between `bind_agent` and `add_sdk_owner` of a take, `owns_sdk_host` is false.
  - A `lost()` or an `Unadmitted` of another take of the same task that runs in that window revokes the capability
    the first has just passed to its host.
- **Missing to confirm**: it has the same requirement as H-ENGINE-1 (two concurrent takes of the same host). That
  race was confirmed as F-ENGINE-12, whose branch 1 reached `lost()` → `host_ended(agent)` while another take
  held the host. **Since #613** (F-ENGINE-12 fixed) every takeover of a task, the model change's included, runs in
  its `TakeoverTurn`, and the `lost()` of a failed take runs inside that turn (`not_taken` in `take_again` and
  `take_over_unowned`), so that path no longer reaches another take's window. Left to check: whether a `lost()` from
  an `Owner`'s own failure (`sdk_owner.rs`, the `replace_ended_host` and `lost_because` paths, which run outside
  any turn with the owner already reading as ended) can overlap a takeover started by something that checks only
  `owns_sdk_host` (`provider_transition`'s `retake` after a move, a retake from the host-lost card). Not tested,
  so it stays a hypothesis. What remains to check is the rest of H-ENGINE-8 (that
  the revocation leaves the new host without a credential).
- **Proposed test**: with `engine-doubles::agent_host`, a barrier at `after_owner_reserved` of take A, after its
  `bind_agent`; run `lost()` of the same task, release the barrier and check `resolve_bearer` with A's capability.
  Today it would give `forbidden`.
- **Probable fix**: `lost()` and `Unadmitted` revoke the digest they issued, like `EndedCapability`, never
  `revoke_agent`.

#### H-ENGINE-9 · The seals of a task without an owner pile up in memory and every owner walks them on waking
**Severity if confirmed**: S3 (memory and CPU). **Overlap**: none stated.
- **Path**: every commit that touches an SDK task with a pending offer or a prepared control puts a `Committed` in
  `Seals` (`crates/store/src/lib.rs::commit`, `crates/engine-kernel/src/domain_runtime.rs::commit`). Only a `take_of` by an owner of that task takes
  it out (`crates/engine-kernel-api/src/domain_runtime/seals.rs::take_of`). If the task has no owner (host released and paused, host-lost card open), its seals
  stay, and `wait_for` of **all** owners walks the whole queue on every turn of the loop (`wait_for`).
- **Missing to confirm**: measure whether on a normal day there are tasks often touched without an owner (for example
  with messages while paused).
- **Proposed test**: an `engine-kernel` test: `put` N `Committed` of a task `t-x` without an owner and check the
  queue size. The right result would be that it stays at the last permit of `t-x`, because the store says the last
  one replaces the earlier ones (`crates/engine-sdk/src/launch_profile.rs::node_environment`).
- **Probable fix**: in `put`, replace the earlier dispatch permit of the same task instead of accumulating it.

### Refuted or no problem (so they are not repeated)
- **SDK-node hooks that revoke their capability with `SessionEnd`**: does not happen. No hook of an SDK node
  calls the daemon: the host refuses what a node may never run in its own process (`agent-host/node-veto.ts`).
- **Seals discarded by `domain.seals.take(&task)` without using the result** (`crates/engine-sdk/src/sdk_owner.rs::launch_prepared`, `end_unowned_host`): a
  `TellNode` or an interrupt committed in that window loses its permit, but the next commit that touches the task
  issues them again (`crates/store/src/lib.rs::commit`), and the freshly installed host confirms observations right away.
  It does not get stuck.
- **`compact_ended_tasks` in an infinite loop**: the pass is gone: ended tasks' cards keep their whole text and leave
  memory instead (M-LIFE-21); nothing issues `CompactEndedTasks` any more.
- **`live_agents` withdraws the capability of a node that is still closing**: a task only becomes terminal after
  draining its execution (`Drained::Execution`, `crates/domain-model/src/lifecycle.rs::Drained`), so no live host needs the
  credential.
- **Retry of "Resume" with the answer lost (`PauseResume::carries_out` leaves no receipt)**: the server's action
  journal repeats the result by action id (M-STORE-7), so the app does not reach `carries_out` again.
- **`execute_bearer_once` without `observers.committed`**: it is documented, and the commands those observers react
  to (`TellNode`, `AnswerQuestion` with `RETAKE`/`ALWAYS`/`resume`, `SetModel`…) are only emitted by the daemon or
  the user.
- **Lock order**: no path takes `store` and then `authority`.
- **The close of #505 waits forever for a handoff** (checked at `3fc0370ea`): it does not. `Owner::end` waits only
  while one `dispatch` or `control` call runs (`crates/engine-sdk/src/sdk_owner.rs::begin`); the provider bounds that call's write and
  receipt by `io_timeout` (`crates/provider-host/src/adapter.rs::deadline`, at most 300 s), no stopper holds the store or
  `Owners.held` while it waits, and the owner thread never stops its own `Owner` (the stops a gate pass or a commit
  reaches run on threads of their own: `close_hosts_of_ended_nodes`, `crates/engine-sdk/src/sdk_owner.rs::close_hosts_of_ended_nodes`, and `halt`,
  `halt`). A permit refused by a
  closed gate is put back unclaimed, so no claim is left open by it.

Minor notes without finding status:
- A storage failure (not a domain one) in `commit`/`execute_bearer_once` does not call
  `prepared.discard_uncommitted` (`crates/engine-kernel/src/domain_runtime.rs::commit`, `execute_bearer_once`), so the copied attachments stay until
  file retention (#503).
- `raise_capacity_card` checks and creates outside the `authority` lock (`raise_capacity_card`), and its id carries
  `now_millis`. Two starts that fail for capacity at the same time can leave two cards (S3, very rare since #364).

### M-ENGINE-30 · Build volumes that hold a start (implicit, derived)

```toml state-machine
id = "M-ENGINE-30"
code = ["crates/engine-admission/src/build_volumes.rs::Named", "crates/engine-admission/src/build_volumes.rs::Checkouts", "crates/engine-admission/src/build_volumes.rs::Readings", "crates/engine-admission/src/admission.rs::volume_held_last"]
truth = ["memory", "file:machine-incident.json"]
```

- **Kind**: implicit. Whether a start is held by a volume other than the Mac's own is derived at each gate snapshot
  (`volume_held_last`) from the domain's open tasks, their launch plans and worktrees, the chosen worktrees folder, the
  named paths and the disks as read since the last sample. No incident, card or timer of its own.
- **Source of truth**:
  - `Named` (task → at most 8 paths its node named), **saved** in `machine-incident.json`; the only fact kept. An
    older daemon's file has no such field and reads as none;
  - `Checkouts` (launch folder of each open task, a copy of its stored launch plan) and `Readings.volumes` / `links`:
    caches in memory, read again after each new sample;
  - `Readings.low` (volumes that were low, for the margin to recover): memory only.
- **States of a queued start**: free, or held by one volume (the one with least free). A held one goes behind every
  free one (`Hold::BuildDisk`), keeping its order among the held.
- **Transitions**:

| From | Event [guard] | To / effect |
|---|---|---|
| free | a watched volume is under 5 GB usable or 2 GB free | held |
| held | the volume has 7 GB usable and 3 GB free, or cannot be read, or is read-only or on the network | free |
| held | no folder, link or named path of the task leads to it any more | free |
| any | its task is over | gone from the queue; its named paths are forgotten at the next sample (`forget_named`) |

- **No state without a way out**: the row names the disk and how it was reached, so the user frees space there,
  deletes the link or unmounts it; an unreadable volume never holds. Nodes at work are never held by it.
- **Old facts**: naming the same path again moves it to the end of the list and holds nothing twice.
- **Persistence and restart**: the named paths survive; the margin does not, so after a restart a volume holds only
  while under the low line, as the Mac's own disk does.
- **Concurrency**: the launch plans are read with the live read connection before the gate is locked
  (`learn_checkouts`, called by `queued_launches`). `Checkouts` and `Readings` have their own leaf mutexes; `Named`
  is under the `Mutex<Record>`. `Readings` is emptied by each new sample (`sample`) and by a newly named path.
- **Time**: decides nothing; every change follows a sample, a named path or a domain fact.

### M-ENGINE-32 · What an agent was told of the specs it changes and of clashes (`edit_notices`, `edit_notice_checkouts`, `clash_notices`)

```toml state-machine
id = "M-ENGINE-32"
code = ["crates/system/src/edit_notices.rs::Notices", "crates/system/src/edit_notices/changes.rs::Checkout", "crates/store-sqlite/src/edit_notices.rs::claim_edit_notices", "crates/store-sqlite/src/edit_notices.rs::save_edit_notice_checkout", "crates/system/src/clashes.rs::Clashes", "crates/store-sqlite/src/edit_notices.rs::claim_clash_notices"]
truth = ["sqlite:edit_notices", "sqlite:edit_notice_checkouts", "sqlite:clash_notices"]
```

- **Kind**: implicit. A component of the specs is, for one `(session, agent)`, not told or told (a row of `edit_notices` with `forgotten = 0`). A checkout of a session is not looked at or has a last look (its row of `edit_notice_checkouts`: the commit and the content of the uncommitted files). A clash (another task of the repository changed the same lines of a file) is, for one `(session, agent)`, not told or told (a row of `clash_notices` with `forgotten = 0`).
- **Source of truth**: the three tables of `domain.db`, written outside the domain's commands through `NoticeLog` (`crates/engine-ports/src/edit_notices.rs::NoticeLog`). What `Notices` holds in memory is not a truth of either: `known` and `reading` cache what Probata said of a file, `looking` serializes the looks at a checkout, and `held` keeps the changed files of a provider that takes no text now until it collects them. Nor is what `Clashes` holds: what each worktree held, the verdicts and the `pending` checkouts.
- **Moves**:

| From | Event [guard] | To / effect |
|---|---|---|
| not told | a change touches the component (`claim_edit_notices`) [no row with `forgotten = 0`] | told; only the call that added the row names the component in its notice |
| told | the same change again, a retry or a concurrent call | told; the unique index ignores the insert |
| told | the agent's context is compacted (`forget_edit_notices`) | not told; the row stays with `forgotten = 1` and the next change adds another |
| clash not told | a look finds it (`claim_clash_notices`) [no row with `forgotten = 0`] | told; only the call that added the row names the file in its notice |
| clash told | the agent's context is compacted (`forget_edit_notices`) | not told; the row stays with `forgotten = 1` |
| not looked at | the session starts, or a command ran | looked at |
| looked at | a command ran, or the edit tool wrote a file | looked at, with the new content; only what differs from the last look counts as changed |
| any row | a retention pass that folds ended tasks into their week (`crates/store-sqlite/src/metrics_fold.rs::tasks_into_weeks`, M-STORE-13) | deleted: the notices of those tasks, and the notices and last looks older than `TASKS_MS` (but not the notices of a task whose figures are still kept); the clash notices by the same rule |

- **Invariants**: one row with `forgotten = 0` per `(session, agent, component)` (`edit_notices_told`) and per `(session, agent, other task, file)` (`clash_notices_told`); one last look per `(session, root)`.
- **Persistence and restart**: the three tables survive a restart, so it tells nothing again. `pending` does not: its checkouts are looked at again at their next event. `held` does not: its files are already in the last look, so they are not reported unless they change again.
- **What a notice can lose**: the last look moves before the specs are read, so a reading that fails or passes `LIMIT` gives no notice for that change and records nothing as told; the component is told at the next change that touches it. A component is recorded as told before the agent receives the answer. A look for clashes that passes its own `LIMIT` gives no notice and records nothing as told; it ends by itself and what it read is kept for the next event.

## Persistence, journals, deferred effects and restarts (`STORE`)

Scope: `crates/store`, `crates/store-sqlite`, `crates/domain-store-schema`, the outbox and its consumers,
`delivery_attempts`, `operation_journal` / `action_results` / `service_receipts`, the provider observation journal,
read index publication, startup (replay, preflight, migrations), JSON state files in the home folder, and the relaxed
durability used by tests. Audited at commit `1567967b9`. The overlap of each finding was checked against the
related-coverage notes and the open-issues list in a second pass, which also confirmed F-STORE-4.

### M-STORE-1 · Domain message outbox (`domain_outbox` + `delivery_attempts`)

```toml state-machine
id = "M-STORE-1"
code = ["crates/domain-store-schema/schema.sql::domain_outbox", "crates/core/src/delivery.rs::State", "crates/store-sqlite/src/lib.rs::claim_in", "crates/store-sqlite/src/lib.rs::finish_message"]
truth = ["sqlite:domain_outbox", "sqlite:delivery_attempts", "sqlite:domain_message_user_targets", "sqlite:domain_messages"]
```

- **Kind**: explicit in SQL (state CHECKs); transitions are implicit in code (no transition trigger).
  **Defined in**: `crates/domain-store-schema/schema.sql::domain_messages`; written in the command commit
  `crates/store-sqlite/src/command.rs::stage`; claim/finish/resolve in `crates/store-sqlite/src/lib.rs::claim_in`
  (`claim_in`), `finish_message` (`finish_message`), `resolve_uncertain_authenticated` (`resolve_uncertain_authenticated`), `resolve_uncertain`
  (`resolve_uncertain`), `discard_expired_orchestrator_messages` (expiry); recovery on open `open`; orchestrator batches
  `crates/store-sqlite/src/batch_recovery.rs::reconcile_orchestrator_batch`.
- **Source of truth**: SQLite (`domain_outbox.state` = state of the last attempt; `delivery_attempts` = history per
  attempt with `version`). **Copies and derivatives**: `orchestrator.json.active_run.attempts` (attempt id + version,
  JSON), in-memory maps `retry_after`/`first_seen` of the worker (`crates/daemon-server/src/domain_delivery.rs::run`,
  lost on restart, harmless).
- **States**: outbox `pending | dispatching | uncertain | handed | retryable | discarded`; attempt
  `dispatching | uncertain | handed | retryable | discarded`.
- **Events, guards, effects / allowed transitions**:

| From | Event [guard] | To | Effect |
|---|---|---|---|
| — | command commit with a `DomainEffect` | pending | row in `domain_messages` (+ `domain_message_user_targets` if `NotifyUser`), same transaction |
| pending/retryable | `claim_in` [orchestrator message, not a user one, `at` < now−24 h] | discarded | none |
| pending/retryable | `claim_in` | dispatching | new attempt `dispatching` v1 |
| pending/retryable | `discard_expired_orchestrator_messages` [orchestrator, >24 h] | discarded | — |
| dispatching | `finish_message(id, v)` [attempt `dispatching` and same version] | uncertain/handed/retryable/discarded | version+1 |
| dispatching | `DomainStore::open` (restart recovery) | uncertain | attempt v+1, `daemon_restarted_after_claim` |
| uncertain | `resolve_uncertain[_authenticated]` [same version] | retryable / discarded | v+1, `explicit_user_reconciliation`; the authenticated variant stores `local_command_results` |
| dispatching/uncertain (batch) | `settle_orchestrator_batch` | handed/discarded/retryable | all attempts of the batch |

- **Push the relay could not hand to Apple** (`apns_retry_later`, nothing accepted by any device): `retryable`,
  retried after 30 s, 2 min and 5 min; past `PUSH_LIFETIME` → `discarded` (`apns_retry_exhausted`). A partial or
  unknown answer stays `uncertain`, so it is never sent twice.
- **Rejected**: `finish_message` with a different version/state returns `Ok(false)`; the user worker turns that into
  an error (`crates/daemon-server/src/domain_delivery.rs::deliver_from_runtime`, `ensure!`) that takes down the worker and the daemon
  (`crates/alondrad/src/lib.rs::supervise_workers`). `resolve_uncertain_authenticated` returns a typed `delivery_uncertain`.
- **Terminals**: `handed`, `discarded`. `retryable` is not terminal (it goes back to `dispatching`). Nothing reopens
  `handed`.
- **Consumers**: users and SDK nodes → `domain_delivery::run` (`crates/daemon-server/src/domain_delivery.rs::run`); orchestrator →
  `engine-orchestrator/src/domain_orchestrator.rs` (batches).
- **Invariants**: enforced: states by CHECK; a single live attempt per message in practice (the claim requires
  `pending/retryable`); ids never reused (there is no `DELETE` of `domain_messages`/`delivery_attempts`).
  **Enforced since G3**: only one daemon opens the database as writer (`daemon.lock`, F-STORE-1).
- **Persistence and restart**: `dispatching` → `uncertain` (never redelivered just because of a restart). Delivery to
  an SDK node is idempotent by `command_id = tell-outbox-{message.id}` while the receipt lives (one week). User push:
  `uncertain` counts as already notified (`user_push_handed`, `crates/alondrad/src/lib.rs`).
- **Concurrency**: everything under the store `Mutex` (`DomainRuntime.store`) and `IMMEDIATE` transactions.

### M-STORE-2 · Command commit and idempotency (`command_audit`, `semantic_receipts`, `local_command_results`, `command_bodies`)

```toml state-machine
id = "M-STORE-2"
code = ["crates/store-sqlite/src/command.rs::stage", "crates/store-sqlite/src/retention.rs"]
truth = ["sqlite:command_audit", "sqlite:semantic_receipts", "sqlite:local_command_results", "sqlite:command_bodies", "sqlite:legacy_schedule_receipts"]
```

- **Kind**: implicit (existence of rows). **Defined in**: `crates/store-sqlite/src/command.rs::stage`,
  `crates/alondrad/src/lib.rs`, retention `crates/store-sqlite/src/retention.rs`.
- **States per command**: not seen → committed (audit + body + receipt [+ local result]) → receipt expired (>7 days:
  no body or receipt, audit keeps the type). `local_command_results` never expires.
- **Guards**: same `(actor, command_id, epoch)` with a different digest → `idempotency_conflict`; same → returns the
  stored result (`replayed: true`) without effects. Rejected commands write no receipt.
- **Persistence and restart**: everything in the same SQLite transaction as the domain change and the outbox
  (atomic).
- Note: `local_command_results` has no retention policy (`crates/store-sqlite/src/retention.rs::POLICIES`): it grows without limit (S3, not an
  invalid machine).

### M-STORE-3 · Read index publication (`ReadSnapshot`)

```toml state-machine
id = "M-STORE-3"
code = ["crates/domain-model/src/read_index.rs::ReadSnapshot", "crates/engine-kernel/src/domain_runtime.rs::publish"]
truth = ["derived"]
```

- **Kind**: explicit (a state+index pair of one revision). **Defined in**:
  `crates/engine-kernel/src/domain_runtime.rs::publish` (`publish`), `commit` (`commit`), `own`
  (`own_projected`), `crates/domain-model/src/read_index.rs::pair` (`pair`, `stale_revision`).
- **Source of truth**: SQLite; in-memory derivative `snapshot: RwLock<Arc<ReadSnapshot>>`; store cache
  (`Cached{state,data_version,total_changes}`).
- **Transition**: SQLite commit → (under the store mutex) `publish` builds the index of the new state on the one of
  the revision before it (`ReadSnapshot::build_after`, `crates/domain-model/src/read_index/node_changes.rs::build_after`, calls
  `ReadIndex::build_after`, `crates/domain-model/src/read_index.rs::build_after`) and replaces the `Arc`; readers get a coherent `Arc`. The build
  starts from the earlier index's parts (`inherit`, `crates/domain-model/src/read_index.rs::inherit`) and works out again only what moved
  between the two states: the tasks, pull requests, cards and agents that differ (`Builder::moved`) and, for the task
  readings, those `Builder::unsettled` names. A reading of an ended task is kept only when nothing it reads from
  changed (`Builder::kept`, `crates/domain-model/src/read_index.rs::kept`); the schedule is shared when the states' schedules are equal.
  When the data epoch differs there is no earlier index to build on and it is built whole (`crates/domain-model/src/read_index.rs::build_after`).
  `live::Facts::observe` invalidates if the reader's `max(revision)` > the published revision
  (`crates/daemon-server/src/views/live.rs::observe`).
- **Result**: no mix of revisions served and no lost revision found: all publications happen under the same mutex and
  in commit order; a repeated command returns the same `Arc` (`ptr_eq`).
- **No state without a way out**: every revision's index is built from the previous published one or whole; a kept
  reading is never final, because the next build re-checks it against the state it is built from.
- **Old answers are not applied again**: a reading kept from the earlier index is served only when `kept` finds the
  task ended, not among the unsettled tasks (those the revision changed, those a changed card belongs to), with no
  waiting card, plan refusal, open dependency or blocker, the same lifecycle as before and unchanged pull requests;
  any other task is read again. The test support builds the index whole for every state it checks and requires it to
  equal the incremental one (`crates/domain-model/src/read_index.rs::assert_index_matches`), so a stale kept reading fails there.
- **Persistence and restart**: nothing is stored: the index is derived; after a restart the first index is built whole
  from the loaded state (`ReadSnapshot::build`, `crates/engine-kernel/src/domain_runtime.rs::open_observed`), and the earlier one is never trusted across an epoch.
- **Concurrency**: publications happen under the store mutex in commit order, so each index builds on the one of the
  revision just before it; readers hold an `Arc` and never see a half-built index.
- **Time decides nothing**: no timer takes part in the build.

### M-STORE-4 · Host dispatches (`lifecycle_dispatches`) and certainty (`provider_receipt_proofs`)

```toml state-machine
id = "M-STORE-4"
code = ["crates/store/src/lib.rs::DispatchPermit", "crates/store/src/lib.rs::recover_prepared", "crates/store/src/lib.rs::unresolved_commands", "crates/store/src/receipt_proofs.rs"]
truth = ["sqlite:lifecycle_dispatches", "sqlite:provider_receipt_proofs"]
```

- **Kind**: explicit in SQL (trigger `lifecycle_dispatch_transition`, `crates/store/src/schema.sql`).
- **States**: `prepared → claimed → handed | rejected | uncertain`; `prepared → revoked`. View
  `lifecycle_dispatch_certainty` (`crates/store/src/receipt_proofs.rs::SCHEMA`): an `uncertain` with agreeing proofs
  reads as `handed`/`rejected`.
- **Deferred effect**: the permit (`DispatchPermit`) is issued after the commit (`crates/store/src/lib.rs::commit`);
  a cut before sending leaves `prepared`, which `recover_prepared` reissues. A `claimed` without a receipt is resent
  with the exact bytes on adoption (`unresolved_commands`, `crates/store/src/lib.rs::unresolved_commands`); with no recorded command, no host
  received it (`unrecorded_commands`).
- **Terminals**: `handed/rejected/revoked`; `uncertain` is terminal in the table, certainty is complemented with
  proofs.
- **Invariants**: a `Completed/Cancelled` task cannot commit with open dispatches (`UnresolvedDispatch`,
  `crates/store/src/lib.rs::commit`).

### M-STORE-5 · Provider observation journal

```toml state-machine
id = "M-STORE-5"
code = ["crates/store/src/lib.rs::accept_observation", "crates/store-sqlite/src/discarded_observations.rs"]
truth = ["sqlite:provider_observations", "sqlite:provider_observation_heads", "sqlite:provider_normalization_checkpoints", "sqlite:provider_discarded_observations", "sqlite:task_context_gaps", "sqlite:task_context_items", "sqlite:task_context_pins", "sqlite:task_context_usage"]
```

- **Kind**: explicit (gapless cursor + monotonicity triggers). **Defined in**: tables `provider_observations`,
  `provider_observation_heads`, `provider_normalization_checkpoints` (`crates/store/src/schema.sql::provider_normalization_checkpoints`),
  `provider_discarded_observations` (`crates/store-sqlite/src/discarded_observations.rs`).
- **Transitions**: `accept_observation` (`crates/store/src/lib.rs::accept_observation`): same cursor and digest → `Duplicate`;
  different digest → `ObservationConflict`; cursor ≠ head+1 → `ObservationGap`. Checkpoint (`crates/store/src/lib.rs::put_normalization_checkpoint`) only
  advances, only to the head, with `expected_previous`. Retention frees bytes below the checkpoint (trigger
  `provider_observation_immutable`) and deletes those of non-current executions (`crates/store/src/retention.rs::retain_evidence`).
- **Result**: cursors without jumps or undetected duplicates; after deleting rows of non-current executions,
  `accept_observation` already rejects with `StalePermit` before looking at the cursor.
- **Discard**: when the owner discards an observation whole, it records it in `provider_discarded_observations` and
  also stages `RecordUnappliedEvidence` on the task's lifecycle: `TurnEnd` if the skipped observation ended a turn,
  `Unreadable` otherwise (`Witnessing`, `crates/agent-application/src/lib.rs::Witnessing`;
  `crates/store-sqlite/src/owner.rs::discard_observation`). If the lifecycle refuses that record too, the owner only logs it.

### M-STORE-6 · Orchestrator batches in the store (`orchestrator_batch_runs/effects/reports/tool_operations/decisions`, `orchestrator_deliveries`)

```toml state-machine
id = "M-STORE-6"
code = ["crates/store-sqlite/src/batch_effects.rs::record_batch_report", "crates/store-sqlite/src/batch_effects.rs::finish_batch", "crates/store-sqlite/src/batch_recovery.rs"]
truth = ["sqlite:orchestrator_batch_runs", "sqlite:orchestrator_batch_effects", "sqlite:orchestrator_batch_reports", "sqlite:orchestrator_tool_operations", "sqlite:orchestrator_batch_decisions", "sqlite:orchestrator_deliveries"]
```

- **Defined in**: `crates/store-sqlite/src/batch_effects.rs::SCHEMA`, `batch_recovery.rs`.
- **States**: run `ended 0|1`; tool operation `started → succeeded | uncertain`; reports with a cursor that only
  moves forward: the batch host acknowledges the host events it does not report (`host_state`), so a report may
  skip cursors, never go back, and a replayed cursor must carry the same evidence and report
  (`record_batch_report`, `crates/store-sqlite/src/batch_effects.rs::record_batch_report`); effects pin their receipts (`pinned`) until `finish_batch`.
- The recovery logic (what the orchestrator does with these states on restart) belongs to the orchestrator area.

### M-STORE-7 · Local action journal (`action-results.sqlite`) and operation journal (`operation_journal`)

```toml state-machine
id = "M-STORE-7"
code = ["crates/daemon-server/src/views/action_results.rs::recover_interrupted", "crates/daemon-server/src/operation_journal.rs"]
truth = ["sqlite:action_results", "sqlite:operation_meta", "sqlite:operation_issuers", "sqlite:operation_retired"]
```

- **Defined in**: `crates/daemon-server/src/views/action_results.rs::recover_interrupted`, `crates/daemon-server/src/views/action_results.rs::Admission`,
  `crates/daemon-server/src/operation_journal.rs::initialize`.
- **Kind**: explicit (`state` column) in a SQLite database **different** from `domain.db`.
- **States**: `executing → completed | interrupted (startup) | retired`. Operations: `pending_count`, ranges retired
  per sender and generation; a change of binding/epoch → new generation and deletion of the sender's rows.
- **Deliberately split state**: the effect lives in `domain.db` and the result in `action-results.sqlite`; a cut
  between them leaves `interrupted` and the client receives "unknown" (`UnknownReason::Interrupted`), never a
  re-execution.
- A non-200 response leaves the row `executing` without an owner until restart or acknowledgement (the client later
  gets "unrecorded" instead of the original rejection; S3).

### M-STORE-8 · Encrypted service receipts (`service-receipts.sqlite`)

```toml state-machine
id = "M-STORE-8"
code = ["crates/daemon-server/src/service.rs::recover_interrupted"]
truth = ["sqlite:service_receipts", "sqlite:attempts"]
```

- **Defined in**: `crates/daemon-server/src/service.rs::execute`, `crates/daemon-server/src/service.rs::accept_classified`.
- **States**: `accepted → executing → completed`; `executing → interrupted` (startup); `interrupted` with the same
  digest → back to `executing` but answered "uncertain" (409) except reads; `retired`. Concurrent duplicates are
  filtered by the `inflight` map.

### M-STORE-9 · Opening and migrating `domain.db`

```toml state-machine
id = "M-STORE-9"
code = ["crates/store-sqlite/src/domain_database_migration.rs::Phase", "crates/store-sqlite/src/domain_database_migration.rs::migrate_and_fence", "crates/store-sqlite/src/lifecycle_migration.rs"]
truth = ["file:database-migration.json", "derived", "sqlite:domain_meta", "sqlite:lifecycle_journal_format"]
```

- **Defined in**: `crates/store-sqlite/src/lib.rs::open` (`open`), `lifecycle_migration.rs` (schema 4→5, all in one
  transaction with a prior copy), `domain_database_migration.rs` (rename `domain-v2.db`→`domain.db`, marker
  `database-migration.json` Prepared/Committed with digests and folder fsync).
- **States**: `user_version` ∈ {0 (new), PREVIOUS (migrates), SCHEMA (opens)}; anything else → rejects, preserving the
  database. Schema migration and `user_version` in the same transaction: there is no half migration.
- **Restart recovery included in every `open`** (not only at daemon start): `delivery_attempts/domain_outbox`
  `dispatching→uncertain`, `schedule_runs launching→interrupted`, `launch.state dispatching→uncertain`
  (`crates/store-sqlite/src/lib.rs::open`).

### M-STORE-10 · Startup sequence (composite)

```toml state-machine
id = "M-STORE-10"
code = ["crates/alondrad/src/lib.rs::run", "crates/alondrad/src/assemble.rs", "crates/engine-ports/src/domain_cutover.rs::Phase"]
truth = ["derived"]
```

`crates/alondrad/src/lib.rs::run` and `crates/alondrad/src/assemble.rs::assemble`:
1. `home_renames::apply`, `refuse_legacy_home`, `migrate_and_fence` (exclusive lock only if there is a marker or a
   cutover), `retire_empty_older_sidecar`;
2. `HomeLock::shared` (shared with the CLI) and `ensure_ready`;
3. `HomeLock::daemon` (exclusive `daemon.lock`: a second daemon stops here while the holder the file names lives, and
   waits for the kernel's unlock event when it is dead and its child still has the lock, F-STORE-1), then `wiring::open` → `DomainStore::open` (recovery of M-STORE-9) + `recover_settings` + `fill_task_*` + `load` (replay)
   + `capabilities::load` + commands `ReviewWaits` and `AcknowledgeRequestTasks`;
4. `DomainDaemon::over` (`Auth::open`);
5. `assemble`: `service.recover_interrupted()` and `action_results::recover_interrupted` (`crates/alondrad/src/assemble.rs::assemble`),
   **before** `TcpListener::bind` (`crates/alondrad/src/assemble.rs::assemble_with`); SDK adoption (`prepare_workers`) after the bind.
- Only processes supervised by launchd wait for a live process to free the home folder (`crates/alondrad/src/lib.rs::main`,
  `relaunch::wait_until_free`); any daemon waits for a dead daemon's child to let go of `daemon.lock` (step 3).

### M-STORE-11 · Append-only step journals

```toml state-machine
id = "M-STORE-11"
code = ["crates/store-sqlite/src/provider_transition.rs", "crates/store-sqlite/src/account_move.rs"]
truth = ["sqlite:provider_transition_steps", "sqlite:account_move_steps"]
```

- `provider_transition_steps` (`crates/store-sqlite/src/provider_transition.rs::SCHEMA`): phases
  `requested → draining → source_fenced → context_ready → target_admitted → target_ready → consumed → done`, with
  shortcuts, `aborted`/`uncertain` from any non-terminal, and **`done → start_refused → done`** (a terminal that
  reopens, only with `deferred_start`). One open per task (trigger).
- `account_move_steps` (`account_move.rs`): planning is disabled (`bail!`), only old moves are read.

### M-STORE-12 · State in JSON files in the home folder (implicit machines split with SQLite)

```toml state-machine
id = "M-STORE-12"
code = ["crates/daemon-engine/src/live.rs", "crates/engine-admission/src/admission.rs"]
truth = ["file:closed-sessions.json", "file:orchestrator.json", "file:admission.json", "file:domain-capabilities.json"]
```

Inventory (helpers: `crates/foundation/src/save.rs::atomic` `save::atomic` does fsync of the file, not of the folder;
`durability::flush` is used by the hand-written writers):

| File | Write | Also in SQLite? | Reconciliation at startup |
|---|---|---|---|
| `closed-sessions.json` (`crates/daemon-engine/src/live.rs::save`) | tmp+rename **without fsync**; an error is only logged | No | None; unreadable → empty silently (`crates/daemon-engine/src/live.rs::persisted_in`) |
| ~~`closed-task-nodes.json`~~ (until G2, #552) | — | Replaced by `Task.released` in `task_released_nodes`, written by the commit of `ReleaseTask`/`RecordNodeEnd` | A daemon that starts deletes the old file; a task whose entry it held is caught by `holder()` (F-STORE-4) |
| `orchestrator.json` (`crates/engine-orchestrator/src/domain_orchestrator.rs::store`) | tmp+rename without fsync | Yes, after the batch claim (`tick_with_clock` → `tick_with_clock`) | Yes, `repair_incomplete` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`); unreadable → retries every 5 s |
| `admission.json` (`crates/engine-admission/src/admission.rs::save`) | `save::atomic` | Partial (pauses in SQLite first) | `crates/engine-admission/src/pauses.rs::look` prunes `owed/resumed` |
| `sdk/<instance>/launch-options.json` (`crates/daemon-engine-model/src/launch.rs::save`) | `save::atomic` | Partial (`selection`), JSON before the commit (`crates/engine-sdk/src/provider_transition.rs::advance`) | Not confirmed |
| `domain-capabilities.json` (`crates/engine-kernel/src/domain_runtime/capabilities.rs::persist`) | atomic with folder fsync | Derived; pruned against SQLite on load | Yes; unreadable → **does not start** |
| `options.toml` + `options.pending` (`engine-kernel-api/src/settings_projection.rs`) | two phases with a receipt in SQLite | Yes | Yes, `provider_settings::recover_store` |
| `options.toml` via `set_node_limit` (`crates/engine-admission/src/admission.rs::set_node_limit`) | tmp+rename without fsync, without looking at `options.pending` | No | — |
| `model-catalog.toml`, `model-prices.json`, `model-data.json` (`crates/daemon-server/src/model_data.rs::save`), `model-reads.json` (`crates/daemon-engine/src/model_reads.rs::record`) | tmp+rename without fsync | No | unreadable → the catalog and prices inside Alondra, and the accounts read their models again |
| `models.toml` (the user writes it by hand; `crates/daemon-server/src/model_data.rs::ModelData::set_automatic` changes only its `update_automatically` line) | tmp+rename without fsync | No | unreadable → the other prices are used and the switch is still obeyed if its line is recognised (`crates/core/src/model_prices.rs::UserModels::parse`) |
| `database-migration.json`, `service-recovery.json` | atomic with folder fsync | — | Yes |
| `config.toml` | tmp+rename without fsync | No | unreadable → does not start |
| `startup-failures.json`, `auto-update.json` (in-place write), several device files | without fsync | No | by default |

```toml state-files
[[file]]
name = "program-updates.json"
writer = "crates/core/src/program_updates/record.rs"
machine = "M-SERVER-D14"
[[file]]
name = "program-updates.unreadable.json"
writer = "crates/core/src/program_updates/record.rs"
machine = "M-SERVER-D14"
[[file]]
name = "admission.json"
writer = "crates/engine-admission/src/admission.rs"
readers = ["crates/engine-ports/src/admission.rs", "crates/alondrad/src/preflight.rs"]
machine = "M-ENGINE-1"
[[file]]
name = "apns.json"
writer = "crates/cli/src/setup.rs"
readers = ["crates/cli/src/doctor/system.rs", "crates/daemon-server/src/push.rs"]
machine = "M-SERVER-D8"
[[file]]
name = "auto-update.json"
writer = "crates/daemon-server/src/updates.rs"
machine = "M-SERVER-D9"
[[file]]
name = "closed-sessions.json"
writer = "crates/daemon-engine/src/live.rs"
machine = "M-LIFE-9"
[[file]]
name = "config.toml"
writer = "crates/core/src/config.rs"
readers = ["crates/engine-sdk/src/sdk_owner/codex_fixtures.rs", "crates/engine-sdk/src/sdk_owner/node_environment.rs", "crates/system/src/codex_account.rs"]
machine = "M-STORE-12"
[[file]]
name = "context-readings.json"
writer = "crates/engine-live/src/contexts.rs"
machine = "M-ENGINE-25"
[[file]]
name = "model-windows.json"
writer = "crates/engine-live/src/contexts.rs"
machine = "M-ENGINE-25"
[[file]]
name = "database-migration.json"
writer = "crates/store-sqlite/src/domain_database_migration.rs"
machine = "M-STORE-9"
[[file]]
name = "device-languages.json"
writer = "crates/daemon-server/src/client_routes.rs"
machine = "M-SERVER-D8"
[[file]]
name = "device-usage.json"
writer = "crates/daemon-server/src/device_usage.rs"
machine = "M-SERVER-D1"
[[file]]
name = "devices.json"
writer = "crates/daemon-server/src/auth.rs"
readers = ["crates/cli-report/src/report/private.rs", "crates/cli/src/service_pair.rs", "crates/alondrad/src/preflight.rs"]
offline_writers = ["crates/cli/src/service_setup/recovery.rs", "crates/daemon-server/src/service/scenario_phone.rs"]
offline_why = "service recovery rewrites it under the home lock while the daemon is stopped; the scenarios' phone writes it in a home of its own before the daemon starts"
machine = "M-SERVER-D1"
[[file]]
name = "direct-denied.json"
writer = "crates/daemon-server/src/direct/pairing.rs"
machine = "M-SERVER-D3"
[[file]]
name = "direct-devices.json"
writer = "crates/daemon-server/src/direct.rs"
machine = "M-SERVER-D3"
[[file]]
name = "direct-iroh.json"
writer = "crates/client-transport/src/iroh_client.rs"
machine = "M-CLIENTS-R7"
[[file]]
name = "direct-macs.json"
writer = "crates/client-transport/src/direct_client.rs"
machine = "M-CLIENTS-R7"
[[file]]
name = "domain-capabilities.json"
writer = "crates/engine-kernel/src/domain_runtime/capabilities.rs"
readers = ["crates/alondrad/src/preflight.rs", "crates/engine-sdk/src/domain_schedule_runner.rs"]
machine = "M-ENGINE-20"
[[file]]
name = "iroh-relay.json"
writer = "crates/daemon-server/src/iroh_terminals.rs"
machine = "M-SERVER-D7"
[[file]]
name = "iroh-terminals.json"
writer = "crates/daemon-server/src/iroh_terminals.rs"
machine = "M-SERVER-D7"
[[file]]
name = "launch-options.json"
writer = "crates/daemon-engine-model/src/launch.rs"
readers = ["crates/cli-report/src/report/collect.rs", "crates/engine-sdk/src/ended_hosts.rs"]
machine = "M-ENGINE-7"
[[file]]
name = "live-activity.json"
writer = "crates/relay/src/activity.rs"
machine = "M-SERVER-R6"
[[file]]
name = "machine-incident.json"
writer = "crates/engine-admission/src/machine_watch.rs"
readers = ["crates/cli-report/src/report/collect.rs"]
machine = "M-ENGINE-11"
[[file]]
name = "model-catalog.toml"
writer = "crates/daemon-server/src/model_data.rs"
readers = ["crates/core/src/model_catalog.rs"]
machine = "M-STORE-12"
[[file]]
name = "model-data.json"
writer = "crates/daemon-server/src/model_data.rs"
machine = "M-STORE-12"
[[file]]
name = "model-prices.json"
writer = "crates/daemon-server/src/model_data.rs"
machine = "M-STORE-12"
[[file]]
name = "model-reads.json"
writer = "crates/daemon-engine/src/model_reads.rs"
machine = "M-STORE-12"
[[file]]
name = "models.toml"
writer = "crates/daemon-server/src/model_data.rs"
readers = ["crates/core/src/model_prices.rs"]
machine = "M-STORE-12"
[[file]]
name = "native-account.json"
writer = "crates/daemon-engine-model/src/account_identity.rs"
readers = ["crates/engine-sdk/src/host_folders.rs"]
machine = "M-PROV-12"
[[file]]
name = "native-auth-account.json"
writer = "crates/daemon-engine-model/src/account_identity.rs"
readers = ["crates/system/src/codex_account.rs"]
machine = "M-PROV-12"
[[file]]
name = "options.pending"
writer = "crates/engine-ports/src/options.rs"
readers = ["crates/alondrad/src/preflight.rs"]
machine = "M-PROV-12"
[[file]]
name = "options.toml"
writer = ["crates/engine-kernel-api/src/settings_projection.rs", "crates/engine-admission/src/admission.rs"]
readers = ["crates/core/src/options.rs", "crates/alondrad/src/preflight.rs"]
machine = "M-PROV-12"
[[file]]
name = "orchestrator.json"
writer = "crates/engine-orchestrator/src/domain_orchestrator.rs"
readers = ["crates/alondrad/src/preflight.rs"]
machine = "M-ORCH-1"
[[file]]
name = "owner.json"
writer = "crates/process-group/src/owner.rs"
readers = ["crates/engine-orchestrator/src/orchestrator_codex.rs", "crates/engine-orchestrator/src/orchestrator_sdk.rs"]
machine = "M-ORCH-1"
[[file]]
name = "public.json"
writer = "crates/cli/src/service_setup.rs"
readers = ["crates/core/src/home_lock.rs"]
machine = "M-SERVER-D1"
[[file]]
name = "revoked-devices.json"
writer = "crates/daemon-server/src/revoked_devices.rs"
machine = "M-SERVER-D2"
[[file]]
name = "sending.json"
writer = "crates/cli-report/src/report/send.rs"
readers = ["crates/cli-report/src/report/bundle.rs", "crates/engine-ports/src/reports.rs"]
machine = "M-CLIENTS-R14"
[[file]]
name = "service-keys/public.json"
writer = "crates/cli/src/service_setup.rs"
readers = ["crates/core/src/home_lock.rs"]
machine = "M-SERVER-D1"
[[file]]
name = "service-pairing-pending.json"
writer = "crates/cli/src/service_pair.rs"
readers = ["crates/cli/src/service_setup/recovery.rs"]
machine = "M-SERVER-D12"
[[file]]
name = "service-recovery.json"
writer = "crates/cli/src/service_setup/recovery.rs"
readers = ["crates/core/src/home_lock.rs"]
machine = "M-SERVER-D1"
[[file]]
name = "service.toml"
writer = "crates/cli/src/service_setup.rs"
readers = ["crates/cli-report/src/report/mod.rs", "crates/cli/src/commands.rs", "crates/cli/src/doctor/system.rs", "crates/cli/src/service_pair.rs", "crates/core/src/home_lock.rs", "crates/core/src/service_config.rs", "crates/daemon-server/src/domain_delivery.rs", "crates/daemon-server/src/service.rs"]
offline_writers = ["crates/daemon-server/src/service/scenario_phone.rs"]
offline_why = "the scenario phone writes it only in the end-to-end sandbox, never in an installed daemon"
machine = "M-SERVER-D1"
[[file]]
name = "startup-failures.json"
writer = "crates/host/src/startup.rs"
machine = "M-SERVER-D10"
[[file]]
name = "terminal-service.json"
writer = "crates/client-transport/src/service_client.rs"
machine = "M-CLIENTS-R9"
[[file]]
name = "tui-outbox.json"
writer = "crates/cli-tui/src/tui/outbox.rs"
machine = "M-CLIENTS-R1"
[[file]]
name = "unrecorded-worktrees.json"
writer = "crates/core/src/unrecorded_worktrees.rs"
machine = "M-GH-10"
```

### M-STORE-13 · Retention

```toml state-machine
id = "M-STORE-13"
code = ["crates/store-sqlite/src/retention.rs", "crates/store/src/retention.rs", "crates/store-sqlite/src/sdd_record.rs"]
truth = ["derived", "sqlite:retention_marks", "sqlite:sdd_records"]
```

`crates/store-sqlite/src/retention.rs` (bodies and receipts 7 days, except receipts pinned by batches; message texts of
finished tasks) and `crates/store/src/retention.rs` (observation bytes, commands of non-current executions, texts of
inputs of finished tasks except `uncertain` dispatches). Each pass in its own transaction; none of it is domain state
(the cache is kept).

Since the daemon's memory budget it also deletes the saved tool outputs of a task that last ended a week ago (M-STORE-15), and the daemon repeats `reclaim_space` until no freed pages are left (`crates/engine-kernel/src/domain_runtime.rs::retain`).

`crates/store-sqlite/src/sdd_record.rs` is the one thing here that retention never reaches: `sdd_records` holds one
row per ended task and is derived, never domain state. It is written by `fold` (a task whose history or spend moved on)
and by `write_pending` (an ended task with no row, or whose last history revision is newer than the row's
`folded_revision`), so a restart repeats the write harmlessly (one row per task, an upsert) and a reopened task is
rewritten when it ends again. A row names the model of the implementer trial arm its task took (`trial_arm`, from
`TaskStages.trial_arm`, M-LIFE-19), none outside the trial. The costs of a row stay when the sessions they came from have been pruned. Nothing
decides by time: the fold of the 7-day samples above runs first, and the row keeps what it read.

### M-STORE-14 · Relaxed durability (`alondra_foundation::durability`, PR #493)

```toml state-machine
id = "M-STORE-14"
code = ["crates/foundation/src/durability.rs"]
truth = ["derived"]
```

`crates/foundation/src/durability.rs`: `relax()` does `assert!(under_test())` (`BAZEL_TEST` present,
`crates/foundation/src/lib.rs::under_test`). Callers: `crates/engine-sdk/src/engine_tests.rs::wired`
(`#[cfg(all(test, feature="whole-engine"))]`, `crates/engine-sdk/src/lib.rs`), `crates/daemon-server/src/engine_tests.rs::wired`
(`#[cfg(test)]`, `crates/daemon-server/src/lib.rs`), `crates/alondrad/src/lib.rs::wired` (inside `#[cfg(test)] mod engine`),
`crates/alondrad/tests/binary_smoke.rs::wired` (test binary). Effect: `synchronous=OFF` (`crates/store-sqlite/src/connection.rs::open_as`)
and `flush` without `sync_all`. **Confirmed: it cannot be switched on outside tests** (no caller compiles in
production and the assertion requires `BAZEL_TEST`). `save::atomic` uses its own criterion (`BAZEL_TEST`), not this
switch.

### Other
- `alondra state audit/repair` (`crates/cli/src/state.rs`) only handles the legacy event log `alondra.db`; it does not
  audit or repair `domain.db`. The only audit of the current store is `alondrad --check-database`.

### Findings

#### F-STORE-1 · A second process applies restart recovery to the live database
**Status**: FIXED in `2fc1e9349` (G3, #520). The daemon takes `daemon.lock` exclusively (`HomeLock::daemon`) before `wiring::open` (`alondrad/src/lib.rs`, `open_as_writer`), and `--test-service-push` no longer opens the domain database. Test: `alondrad` `startup_tests::a_second_daemon_is_refused_before_its_restart_recovery_touches_the_live_daemons_deliveries`. Recovery stays inside `DomainStore::open`, where the tests that reopen a store to simulate a restart rely on it; the lock makes the daemon its only production caller on a live HOME.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low · **Overlap**: none found in the `git log` of those
files. No task in the related-coverage notes and no issue in the open-issues list deals with exclusion between daemon
processes. the tests-by-layer work (host model) (point 30, `binary_smoke_test` with `--preflight`) runs the real binary in
tests, but not a second process over a live home folder. New evidence.
- **Invalid state/transition and broken invariant**: an in-flight delivery attempt of the live daemon goes to
  `uncertain` (and `schedule_runs` in `launching` to `interrupted`, local actions and service receipts in `executing`
  to `interrupted`) without any daemon having restarted. Broken invariant: "`uncertain/interrupted` by restart is
  only written by the process that succeeds the one that died".
- **Evidence**:
  1. `alondrad --test-service-push <device>` (documented in `--help`, `crates/alondrad/src/lib.rs::main`) and a hand-started
     `alondrad` do not wait for the home folder to become free: `wait_until_free` only if `supervised`
     (`crates/alondrad/src/lib.rs::main`).
  2. `migrate_and_fence` without `database-migration.json` or cutover returns before taking the exclusive lock
     (`crates/store-sqlite/src/domain_database_migration.rs::migrate_and_fence`); that is the case of every new installation.
  3. `HomeLock::shared` coexists with the live daemon's shared lock (`crates/core/src/home_lock.rs::shared`,
     `try_lock_shared`), `crates/alondrad/src/lib.rs::run`.
  4. `wiring::open` → `DomainRuntime::open_observed` → `files.open` → `DomainStore::open`
     (`crates/engine-kernel/src/domain_runtime.rs::open_observed`), which unconditionally runs
     `UPDATE delivery_attempts SET state='uncertain'… WHERE state='dispatching'`, the outbox one and those of
     `schedule_runs` (`crates/store-sqlite/src/lib.rs::open`), and also commits `ReviewWaits`/`AcknowledgeRequestTasks`
     (`crates/engine-kernel/src/domain_runtime.rs::open_observed`).
  5. For a hand-started daemon, `assemble` also runs `service.recover_interrupted()` and
     `action_results::recover_interrupted` (`crates/alondrad/src/assemble.rs::assemble`) before failing at
     `TcpListener::bind` (`crates/alondrad/src/assemble.rs::assemble_with`).
  6. In the live daemon, `finish_message` requires `state='dispatching' AND version=1` (`crates/store-sqlite/src/lib.rs::finish_message`)
     → `Ok(false)` → `ensure!(finished)` (`crates/daemon-server/src/domain_delivery.rs::deliver_from_runtime`) → the worker returns `Err`
     (`run`) → `supervise_workers` ends the daemon (`crates/alondrad/src/lib.rs::supervise_workers`). The completed local action gets
     `changed==0` → "unrecorded" (`crates/daemon-server/src/views/action_results.rs::execute_recorded`).
- **Minimal sequence**: (1) the daemon claims a push (`dispatching` v1) and waits for APNs; (2) the user runs
  `alondrad --test-service-push phone-1`; (3) that process opens `domain.db` and leaves the attempt in `uncertain` v2;
  (4) APNs answers, `finish_message` returns false, the daemon exits and launchd relaunches it. The push went out but
  is left as uncertain; a scheduled launch in progress is left `interrupted` although it started.
- **Impact**: daemon crash, false delivery evidence, a scheduled launch marked as interrupted (possible duplicated
  manual relaunch), an "unknown" answer for an action that was done.
- **Deterministic test and ablation**: a store test in `store-sqlite` with `test_support::Directory`: open
  `DomainStore` A, seed a message, `claim_message`; open `DomainStore` B on the same file; `A.finish_message(claim,
  Handed)` must return `true`. Today it returns `false`. For the full path: a test in `alondrad` that takes
  `HomeLock::shared`, calls `wiring::open` twice and checks the attempt state. Ablation: remove the proposed guard
  and see it fail.
- **Expected fix and files**: an exclusive writer lock for the daemon (for example the exclusive lock of a
  `daemon.lock` file, or `BEGIN EXCLUSIVE` on a sentinel file) taken before `DomainStore::open`; make
  `--test-service-push` talk to the live daemon or open read-only; move restart recovery out of `DomainStore::open`
  into an explicit step that only the lock owner performs. Files: `alondrad/src/lib.rs`, `core/src/home_lock.rs`,
  `crates/store-sqlite/src/lib.rs::open`.

#### F-STORE-2 · `alondrad --preflight` does not exercise the JSON files the real startup requires
**Status**: FIXED in `2fc1e9349` (G3, #520). The part this group owns: `preflight.rs` copies the startup's JSON and TOML state files into the snapshot (`STATE_FILES`, bytes and permission bits). Test: `daemon-server` `preflight::tests::preflight_refuses_a_state_file_the_real_startup_cannot_read`. The binary smoke test remains referred.
**Class**: CONFIRMED (a coverage gap; whether it fires depends on a future format change) · **Severity**: S2 ·
**Probability**: low · **Overlap**: the tests-by-layer work (host model), point 30 (`//crates/alondrad:binary_smoke_test`
with `--preflight`), tests that the binary starts its preflight, but not what the snapshot copies. New evidence for
that task: its test could include a `domain-capabilities.json` of another format. No open issue.
- **Invalid state/transition and broken invariant**: a binary judged "fit" by preflight that, when it replaces the
  daemon, does not start in the real home folder.
- **Evidence**:
  1. `snapshot` copies only the databases in `DATABASES` and two markers (`crates/alondrad/src/preflight.rs::DATABASES,
     60-96`).
  2. The real startup fails with an unreadable `domain-capabilities.json` or one of another format
     (`crates/engine-kernel/src/domain_runtime/capabilities.rs::load`, `deny_unknown_fields`, `format == 1`) and with an
     unreadable `devices.json` (`daemon-server/src/auth.rs`, `Auth::open` from `DomainDaemon::over_shared`,
     `crates/daemon-server/src/domain_bootstrap.rs::over_shared`).
  3. In the copy those files are missing and defaults are taken, so preflight passes (`crates/alondrad/src/preflight.rs::start`).
- **Minimal sequence**: (1) a version changes the format of `Principal` or of `devices.json`; (2) preflight on the
  real home folder passes; (3) the relaunch starts the new binary, `capabilities::load` fails and it enters the
  failed-starts loop that preflight was meant to avoid.
- **Impact**: a bad binary replaces the daemon and cannot start.
- **Deterministic test and ablation**: a `preflight.rs` test with a home folder that has a `domain-capabilities.json`
  with `format: 2` (or invalid JSON): today `run_for` returns `Ok`; it should fail like `DomainRuntime::open`.
  Ablation: remove the file copy.
- **Expected fix and files**: copy to the snapshot (with the same ownership and mode checks) all the state files the
  startup reads (`domain-capabilities.json`, `devices.json`, `options.toml`/`options.pending`, `config.toml`,
  `service.toml`/`service-recovery.json`, `orchestrator.json`, `admission.json`), or validate their reading in the
  real home folder read-only. File: `alondrad/src/preflight.rs`.

#### F-STORE-3 · "Retry" of an uncertain orchestrator message older than 24 h discards itself
**Status**: FIXED in `2fc1e9349` (G3, #520). A retry of an expired orchestrator message is refused with `delivery_expired` before anything changes (`resolve_uncertain_authenticated`). Test: `store-sqlite` `tests::retrying_an_uncertain_orchestrator_message_past_its_24_hours_is_refused_and_discarding_it_works`.
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: medium (nobody checks `alondra delivery list` daily) ·
**Overlap**: orchestrator area (TTL of its inbox); new evidence on the interaction with `alondra delivery`.
the stalled-node recovery work (phase 4) changes the `ANSWER` deadline of the orchestrator inbox, not the 24 h expiry of the
outbox. No open issue.
**Status**: still holds at `68770a298`. #516 removed the `ANSWER` deadline itself but left the 24 h expiry and the
retry path as they were (its change to `daemon-server/src/domain_delivery.rs` is in a test). One more effect: a
reminder of #516 whose message is discarded this way never counts as read (`orchestrator_notice_read` requires
`handed`, `crates/store-sqlite/src/lib.rs::orchestrator_notice_read`), so the next settle sends a numbered new one instead of acting on it.
- **Invalid state/transition and broken invariant**: `uncertain → retryable` (explicit user decision) → `discarded`
  in ≤10 s without notice.
- **Evidence**: `alondra delivery retry` requires `--checked --confirm-duplicate-risk` (`crates/cli/src/delivery.rs::Command`)
  and the answer says `state: retryable` (`crates/store-sqlite/src/lib.rs::resolve_uncertain_authenticated`); the outbox loop discards every 10 s
  the orchestrator's `pending/retryable` with `command_audit.at` older than 24 h
  (`crates/daemon-server/src/domain_delivery.rs::run`, `crates/store-sqlite/src/lib.rs::discard_expired_orchestrator_messages`), and `claim_in` does the same
  (`crates/store-sqlite/src/lib.rs::claim_in`). The age is measured from the original commit, not from the decision.
- **Impact**: the user's explicit retry decision is silently undone.
- **Deterministic test and ablation**: a store test: orchestrator message with
  `set_message_created_at_for_test(now−25 h)`, claim, finish `Uncertain`, `resolve_uncertain(retry=true)`, then
  `discard_expired_orchestrator_messages(now−24 h)` → today 1 change (discarded). Ablation: count the age from the
  reconciliation.
- **Expected fix and files**: at least, reject the retry with a clear error if it already expired; or count the age
  from the user's reconciliation.

#### F-STORE-7 · A request cleared and then taken back by its task leaves its «cleared» row, and the daemon no longer loads its state
**Status**: FIXED in `2fc1e9349` (G3, #520). Saving a request whose `cleared` went from true to false deletes its
`cleared_requests` row (`store-sqlite/src/repository.rs`). Test: `store-sqlite`
`tests::a_cleared_request_its_ended_task_takes_back_loads_open_after_a_restart`.
**Class**: CONFIRMED (reproduced on `main` 093f26be0 by the test above: the reload failed with
`invalid_input: Cleared Request is still open`) · **Severity**: S1 (every later command fails and the daemon does not
start again until `domain.db` is edited by hand) · **Probability**: low · **Overlap**: found by the audit node after
#530; #536 added a second writer of `cleared = false`.
- **Invalid state/transition and broken invariant**: a request open in memory and «cleared» in SQLite; `validate`
  refuses the loaded state («Cleared Request is still open»).
- **Evidence**: the save only inserted into `cleared_requests` when `cleared` is true and never deleted
  (`repository.rs`), while the load sets `cleared = true` for every row. `AdoptOpenPr` (`domain-model/src/rules.rs`)
  and, since #536, `reopen_requests_with_open_tasks` write `cleared = false`.
- **Minimal sequence**: 1) a request is cleared while its last task is still ending; 2) the task ends with its pull
  request open; 3) the open-PR sweep runs `AdoptOpenPr`: in memory `closed = false`, `cleared = false`, the row stays;
  4) the next full reload (then routine, after each launch dequeue) reads it cleared and open and refuses it.
- **Deterministic test and ablation**: the store test registers a PR, cancels the task, closes and clears its request,
  ends the node, adopts the PR and reopens the database. Ablation: drop the `DELETE` and the reload fails.

#### F-STORE-4 · A released task whose `closed-task-nodes.json` entry is lost is left without a node forever: nothing relaunches it or says so
**Class**: CONFIRMED (it was a hypothesis). Every path that relaunches a released task depends only on that entry, and
none rebuilds it or detects its absence. What depends on a failure is how the entry gets lost (three ways, below). ·
**Severity**: S1: the task is stuck with no way out in the product (no button, no card and no automatic relaunch). ·
**Probability**: low · **Overlap**: issue #323 ("Guarantee an outcome for every dependent on cancel or replace")
covers replacement, which uses `take_out` with `ByItself`. This evidence is new for it: the replaced task can be left
without an outcome if the entry is lost. No task in the related-coverage notes covers it; the stalled-node recovery work
deals with nodes that go silent, not with tasks without a node. Same class of JSON/SQLite split state as F-ENGINE-3.
The `git log` of `live.rs` shows only crate moves.
- **Invalid state/transition and broken invariant**: an open task in `NotStarted`, with no agent and with a launch
  recorded, with no entry in `closed-task-nodes.json`. Broken invariant: "every open task is in someone's hands". The
  domain itself declares it `Ownerless` ("its node is gone and nobody was asked", `crates/domain-model/src/ownership.rs::holder`),
  but that check only runs in tests (`crates/domain-rules/src/ownership_tests.rs::check`): no production code calls `holder()`.
- **Who writes the entry, and in what order**:
  - `node_exit::take_out` (`crates/daemon-engine/src/node_exit.rs::take_out`) commits `ReleaseTask` (`take_out`) and then calls
    `remember_closed_task` (`take_out`). It is used by the user's close (`user_closed`, from `crates/engine-ports/src/node_close.rs::CloseOutcome`, `crates/daemon-engine/src/node_close.rs::remove`, with
    `Relaunch::AskUser`), the orchestrator's replacement (`crates/daemon-engine/src/domain_orchestrator_tools.rs::launch_guarded`) and the aborted
    replacement (`crates/daemon-engine/src/node_exit.rs::user_closed`), the last two with `ByItself`.
  - `task_closer::record_end` (`crates/engine-sdk/src/task_closer.rs::record_end`) commits `RecordNodeEnd`. For a task that went
    back to work, the rule releases it and deletes `wrap_up` (`crates/domain-rules/src/rules.rs::apply`). Then it calls
    `remember_closed_task` with `ByItself` (`domain-model/src/rules.rs`).
  - `remember_closed_task` changes the in-memory map and calls `save` (`crates/daemon-engine/src/live.rs::save`). `save` is
    write+rename without fsync, and a failure is only logged (`save`).
  - At startup, `Live::persisted_in` reads the file; if it is missing or cannot be read, the map is left empty
    without notice (`crates/daemon-engine/src/live.rs::persisted_in`).
- **What the release leaves**: `ExecutionReleased` moves the lifecycle to `Queued`
  (`crates/domain/src/lifecycle/commands.rs::release_execution`), and `materialize` leaves `agent_id = None`, `started = false` and
  `state = NotStarted` (`crates/domain-model/src/lifecycle.rs::same_lifecycle_as`). `needs_a_node_again` is false, because it had an
  agent before and was not terminal (`crates/store-sqlite/src/command.rs::needs_a_node_again`): it does not go back to `launch_queue`.
- **Every exit requires the entry**:
  1. `auto_launch::pass`: without the entry, `relaunching = false`; `task_was_launched` is true and it does
     `continue` (`crates/engine-sdk/src/auto_launch.rs::pass`; `crates/store-sqlite/src/lib.rs::task_was_launched`).
  2. `relaunch_from`, used by the user's «Relanzar» (Relaunch) button (`crates/daemon-engine/src/wiring.rs::relaunch`) and the
     `start_retries` retry: without the entry it returns `conflict` "This task is not waiting for a relaunch"
     (`crates/daemon-engine/src/domain_orchestrator_tools.rs::relaunch_from`). `start_retries::retry` does not even try if `closed`
     is false (`crates/engine-sdk/src/start_retries.rs::retry`).
  3. The «Relanzar» button only appears with `node_closed`, which requires the entry (`crates/views/src/tasks.rs::relaunch_action`,
     `crates/views/src/common.rs::node_closed`).
  4. `start_failures::facts` gives `start = Launched` and `closed = false` (`crates/daemon-engine/src/start_failures.rs::facts`).
     With that, `DomainState::react` produces neither `Retry` nor `Ask(NodeClosed)`
     (`crates/domain-model/src/ownership.rs::obligation_with`): no card.
  5. No deadline rescues it: `obligation_watch` only enforces `HandInput`, `Wake` and `Answer`
     (`crates/domain-model/src/obligation_policy.rs::deadline`), and a queued task owes none of them. Re-checked at `68770a298`:
     since #516 it enforces only `HandInput` and `Wake` (`crates/domain-model/src/obligation_policy.rs::enforced`); the step still holds.
  6. SDK retakes (`to_take`/`unowned`) require `agent_id` (`crates/engine-sdk/src/sdk_owner.rs::unowned`).
  - Only manual exit: the user cancels the task, or asks the orchestrator to launch it. Its `launch_task`
    (`launch_guarded`, `crates/daemon-engine/src/domain_orchestrator_tools.rs::launch_guarded`) does not look at the entry. Nothing suggests either.
- **Three ways to lose the entry**:
  - (a) The daemon dies between the commit and the `save` (`crates/daemon-engine/src/node_exit.rs::take_out→70`, `crates/engine-sdk/src/task_closer.rs::record_end→278`). On
    restart, nothing repeats it: `take_out` filters by `agent_id == agent`, which is already `None`. The
    `task_closer` retry sends `RecordNodeEnd` again, the domain rejects it with `conflict` ("The task has another node
    by now", `crates/domain-rules/src/rules.rs::apply`), and `record_end` returns `Ok(())` without `remember` (`crates/engine-sdk/src/task_closer.rs::record_end`).
    After that, `forget_task_closing` (`finish`).
  - (b) The `save` fails (full disk, which Alondra does experience; see the disk incidents of M-ENGINE-11) and the
    daemon restarts before another `remember`/`forget` rewrites the whole map from memory (`crates/daemon-server/src/views/live.rs::LiveSnapshots`,
    `observe`).
  - (c) The file cannot be read at startup (a broken write after a power cut, F-STORE-5): **all** entries are lost at
    once, without notice.
- **Minimal sequence** (variant b, deterministic with a write failure):
  1. The user closes T's node. `ReleaseTask` is committed.
  2. `save` of `closed-task-nodes.json` fails and is logged. Memory has the entry: the «Relanzar» button shows.
  3. The daemon restarts (update, `alondra update`) before another close.
  4. T appears as a task not started, with no «Relanzar» button or card, and no `auto_launch` pass launches it.
- **Impact**: the task is stuck with no way out inside the product.
- **Deterministic test and ablation**:
  - Pure domain: `DomainState::react` with a released task and `StartFacts { start: Launched, closed: false, node: Gone
    }` returns no reaction, while `holder()` gives `Ownerless`. It is the gap in one line.
  - Engine with `test_support::Directory`: `take_out` with `closed-task-nodes.next` created as a directory (the write
    fails), and then a new `DomainRuntime`/`Live` on the same folder. `auto_launch::pass` (with launch doubles) does
    not launch, `start_retries::react` creates no card and `relaunch_from` gives `conflict`. With the fix, the task
    is relaunched (`ByItself`) or the `NodeClosed` card appears (`AskUser`).
  - Ablation: read the entry from the JSON again instead of SQLite and see the test fail.
- **Expected fix and files**:
  - store the closed node (`name`, `cwd`, `relaunch`) in SQLite, in the same transaction as `ReleaseTask` and
    `RecordNodeEnd`, for example as command data or in a table written by the commit, and derive `closed_task` from
    there;
  - as a safety net, the daemon checks the `holder()` invariant in production and turns an `Ownerless` into a card or
    a relaunch, instead of only in tests;
  - files: `daemon-engine/src/node_exit.rs`, `engine-sdk/src/task_closer.rs`, `daemon-engine/src/live.rs`,
    `store-sqlite`, `domain-model/src/ownership.rs`.
- **Status: fixed** in #552 (commit `56d796f26`); confirmed on `main` at `10ebafced` before the change (the entry
  was still written by `remember_closed_task` after the commit, and `holder()` still had no production caller).
  The closed node is `Task.released`, written by the commit that releases the task (table `task_released_nodes`), and
  `DomainState::react` turns an `Ownerless` released task with no record into the `NodeClosed` card. Final behaviour
  and evidence: [G2](#g2--a-released-task-always-has-a-way-back). Ablations: removing the write of `released` from
  `ReleaseTask` makes `tests::a_released_task_keeps_who_starts_its_next_node_in_the_commit_that_releases_it` fail, and
  makes the engine test after a restart fail: the restarted daemon no longer relaunches the task by itself; removing the `holder()` branch
  of `react` makes `ownership_tests::a_released_task_with_no_record_of_its_closed_node_is_put_to_the_user` fail with no
  reaction.

### Hypotheses

#### F-STORE-5 · State writers without fsync (rename lost after a power cut)
**Class**: HYPOTHESIS (depends on the file system after a power cut) · **Severity if confirmed**: S2-S3.
- **Files involved**: `orchestrator.json` (`crates/engine-orchestrator/src/domain_orchestrator.rs::store`), `closed-*.json` (`crates/daemon-server/src/views/live.rs::Snapshot`),
  `config.toml` (`crates/core/src/config.rs::node_environment_takes_variable_names_only_and_defaults_to_none`), `startup-failures.json`; `auto-update.json` is written in place
  (`crates/daemon-server/src/updates.rs::record_attempt`). `save::atomic` does fsync of the file but not of the folder
  (`crates/foundation/src/save.rs::atomic`). For `orchestrator.json` there is reconciliation with SQLite; for `closed-*` there
  is not.
- **Missing to confirm**: the behaviour of APFS when an unsynced rename is lost; a test is only possible with a `Disk`
  double that loses renames without fsync.

#### F-STORE-6 · `set_node_limit` writes `options.toml` outside the two-phase settings protocol
**Class**: HYPOTHESIS · **Severity if confirmed**: S2 · **Overlap**: the Settings redesign (issues #329, #395, #396
and #397: accounts, limits and model assignment) is going to touch the writers of `options.toml`. New evidence for
them: the node limit is written outside the two-phase protocol. No task in the related-coverage notes.
- `crates/engine-admission/src/admission.rs::set_node_limit` does tmp+rename without looking at `options.pending` or taking the
  settings writer's lock; `provider_settings::recover_store` refuses when `options.toml` changed outside the pending
  transaction (`crates/store-sqlite/src/provider_settings.rs::recover_store`), which would block the next settings read or change.
- **Missing to confirm**: whether the two writers can coincide (a settings change with `options.pending` alive while
  admission adjusts the limit) and what the user sees in that case.

## Pull requests, merges, worktrees, closing and retention (`GH`)

Scope: `crates/engine-github`, `crates/github-gh`, `crates/engine-worktrees`, `crates/system` (the `Worktrees` port),
the worktree and PR part of `crates/engine-sdk/src/task_closer.rs`, file retention
(`engine-ports/src/files_retention.rs`, `engine-kernel/src/retention.rs`) and PR #503. Retention of the store itself
(M-STORE-13) is not repeated here. Audited at commit `1567967b9`.

### M-GH-1 · Pull request state (`PullRequest`)

```toml state-machine
id = "M-GH-1"
code = ["crates/domain-model/src/model.rs::PrState", "crates/domain-model/src/model.rs::PullRequest", "crates/core/src/pr.rs::CheckState", "crates/core/src/pr.rs::PrState"]
truth = ["sqlite:pull_requests", "sqlite:pull_request_tasks", "sqlite:pull_request_aliases", "sqlite:pr_notes_from_github", "sqlite:pull_request_reviews", "sqlite:merge_verdicts"]
states = "crates/domain-model/src/model.rs::PrState"
variants = ["Open", "Closed", "Merged"]
terminals = ["Merged"]
```

- **Kind**: explicit (enum `PrState {Open, Closed, Merged}`) plus the fields `head`, `base`, `merged_head`,
  `allowed_methods`, `review`, `branch` (the head branch of the pull request: the node's hint, then the one GitHub's first good read names). **Defined in**: `crates/domain-model/src/model.rs::NodeEnd`. Transitions in
  `crates/domain-rules/src/rules/merge_rules.rs` (`ObservePrState`), `crates/domain-rules/src/rules/merge_rules.rs` (`RegisterPr`, including the move between tasks) and
  `crates/domain-rules/src/rules/merge_rules.rs` (`NotePrOpened`/`RecordOpenedPr`).
- **Source of truth**: GitHub. **Copies and derivatives**: `DomainState.pull_requests` (table `pull_requests`; owners in
  `pull_request_tasks`; history in `pr_task_history`); `Task.pr_id`/`later_prs`; the server's in-memory PR details cache
  (`daemon-server/src/client_routes/pr_details.rs`); whether GitHub would let each open PR merge, as last read
  for the head it names (`DomainState.merge_verdicts`, `crates/domain-model/src/model.rs::DomainState`, table `merge_verdicts`, written only by
  `ObserveMergeVerdict`, `crates/domain-rules/src/rules.rs::apply`, which refuses a verdict for a PR that is not Open or for another head), read by `domain_verdicts::refresh` with one `PrMerger::verdicts` call per repository (the watcher's batched GraphQL read, each base's rules once per round) every 60 s counted from the last full round, a deadline a change of the domain does not move (`domain_verdicts::verdicts`), while a PR waits to merge (with none the loop sets no timer and waits for a change of the domain, the full rounds starting again 60 s after it), and on a change of the domain only for a PR without a verdict for its head not yet asked about at that head, or whose base changed since it was asked about (`Rounds.asked`, the head and base of each, in memory, cleared by each full round and lost on restart, which costs one read), without the answers about a base the PR no longer has (`domain_verdicts::record`) and with a conflict that merging resolves kept as mergeable (`domain_verdicts::for_the_user`); the reads of `Merger` and of the watcher. Three writers of
  observations have no order between them: the watcher (`domain_github::reconcile`, every 60 s and whenever the watched
  set changes), the merger (`domain_merges::record_merged`/`observe_status`) and `catch_up_task` on delivery.
- **Composite states that matter**: PR x the task's `OpenPrPending` (M-GH-4) x authorization (M-GH-2) x task state.

| From | Event [guard] | To / effect |
|---|---|---|
| (none) | `RegisterPr` (assigned agent) [task is not a reviewer, canonical id, non-empty methods] | Open; `created` |
| (none) | `RecordOpenedPr` (system) [PR is in `opened_prs`] | whatever state GitHub reports |
| Open | `ObservePrState`, different head | Open with the new head; `invalidate(task)`: acceptances and authorizations become invalid |
| Open | `ObservePrState` Closed | Closed; if no open PR is left and a `Close` was pending, `open_pr=None`; if the delivery was "discarded", `cancel`; otherwise a notice to the node that counts the PRs of the task still open, and the open round of validation on its commit (or the one left when it was the last open PR of the task's repository) ends as `Blocked`, a validator on it handing over to an implementer (`end_round_of_closed_pr`) |
| Open/Closed | `ObservePrState` Merged [exact `merged_head`] | Merged; Claimed/Uncertain authorizations at the same head become Confirmed; notice to the node |
| Closed | `ObservePrState` Open | Open (a closed PR can be reopened) |
| (none) or Open, branch not yet read | `RegisterPr` with a `branch` | the record keeps that non-empty branch as a hint (`PullRequest.branch`, column `pull_requests.branch`, never empty; an empty one is dropped on every path); registering again without one keeps it, and registering again with the same head, base and methods records nothing |
| tracked record | `ObservePrAddress` confirmed by a read that names a head branch [first read of the record, or no branch yet] | `branch` becomes the branch the read names, replacing the node's hint; later reads leave it |
| tracked record | `verdict()` of a read (`engine-github/src/pr_identity.rs`) | the same PR when the key matches (a record with a known key is judged by key only); without a key, when the repository differs, the branch is one of the task's worktree branches, the record's `branch` equals the read's head branch, or the head matches: a PR that got a new head is not a reused address |
| tracked Unresolvable record of the same task at the address | `RegisterPr` of the same pull request | the old record leaves the task (Detached); the new record takes the id with the suffix `~2` (`replace_unresolvable_records`) and is the only one a delivery carries |
| Open tracked Unresolvable record without a provider key, beside a Verified record of the same live task at its address [that record knows no other address the old one does not] | any command but `CompactEndedTasks` (`retire_replaced_pr_records`, `rules/pr_identity.rs`) | the old record leaves the task (Detached); a standing delivery that carried it goes back to the node, and a task with no delivery standing is told to present again. A record with another key, a closed or merged one, and one whose address a record took after a rename stay |
| Open | `ObserveMergeVerdict` (system) [same head] | Open; the merge verdict for that head replaces the previous one |
| Closed/Merged, or Open at another head | `ObserveMergeVerdict` | **rejected** `stale_head` |
| Merged | `ObservePrState` not Merged, or different head | **rejected** `invalid_input` ("Confirmed merge cannot be undone") |
| Closed/Merged PR of a terminal task, another head (neither `head` nor `merged_head`) | `RegisterPr` from another task, or `RecordOpenedPr` | it is another PR at a reused address (`finished_pr_of_another_task`, `rules/pr_identity.rs`): the earlier record keeps its task, id and state and gives up the address (`Unresolvable{AddressReused}`, with `Relocate` when it has a locator); the new PR gets its own record and id. If it was the same PR, the provider key joins both |
| any other PR of a terminal task | `RegisterPr` from another task | move: new owner, `state=Open` and `merged_head=None` **without looking at the previous state**, `old.open_pr=None` |
| PR of a live task | `RegisterPr` from another task | **rejected** `pr_owned_by_other_task` |
| Open PR of a task | `CreateTask` with `continues` naming that task [the original's delivery does not wait for the user (`delivery_open`)] | moves to the continuation in the same command (`hand_open_prs`, `checks/open_pr.rs`): new owner, both in `pr_task_history`, `old.open_pr=None`, state and head unchanged; the store's `immutable_pr_ownership` trigger lets a live owner's PR move only to the task that continues it (`task_continuations`) |
| Open PR of a task a live task continues | `CancelTask` of the original (a continuation an older version recorded) | moves to the continuation before the cancel, as above; nothing is delivered or closed |
| Closed/Merged PR of a terminal task, same head | `RecordOpenedPr` from another task | the note in `opened_prs` is dropped, nothing else changes |

- **Terminals**: Merged is terminal by a guard in `ObservePrState`, but `RegisterPr` from another task at the same head rewrites it to Open
  (`crates/domain-rules/src/rules.rs::apply`). This overlaps the stable pull request identity work and is not developed here (see H-GH-2).
- **Invariants**: `state==Merged <=> merged_head.is_some()` (checked in `ObservePrState`); a PR has one live owner
  (checked in `RegisterPr`/`RecordOpenedPr`). **Assumed, not enforced**: that observations arrive in order. There is no
  version token, so an old read applied late invalidates the acceptance (see H-GH-1).
- **Persistence and restart**: everything lives in SQLite through domain commands. Re-applying an identical observation is
  a no-op (`apply` compares before writing, `crates/engine-github/src/domain_github.rs::apply`).
- **Concurrency**: commands are serialized in the domain with `expected_revision` read just before
  (`RuntimeRecords::execute_system_command`, `crates/engine-kernel-api/src/domain_runtime.rs::execute_system_command`). A revision conflict is logged and retried on the next round. Decisions
  are taken on snapshots that can be seconds old (see F-GH-1).

### M-GH-2 · Merge attempt (`MergeAuthorization`)

```toml state-machine
id = "M-GH-2"
code = ["crates/domain-model/src/model.rs::MergeAttemptState", "crates/domain-model/src/model.rs::MergeAuthorization"]
truth = ["sqlite:merge_authorizations", "sqlite:merge_method"]
states = "crates/domain-model/src/model.rs::MergeAttemptState"
variants = ["Unclaimed", "Claimed", "Uncertain", "Confirmed", "Failed"]
terminals = ["Confirmed", "Failed"]
initial = ["Unclaimed"]
transitions = ["Unclaimed -> Claimed", "Claimed -> Confirmed", "Claimed -> Failed", "Claimed -> Uncertain", "Uncertain -> Claimed", "Uncertain -> Confirmed", "Uncertain -> Failed"]
```

- **Kind**: explicit. **Defined in**: `crates/domain-model/src/model.rs::MergeAttemptState`: `MergeAttemptState {Unclaimed, Claimed, Uncertain, Confirmed,
  Failed}` + `valid: bool` + `claimed_by: Option`. Transitions: `AuthorizeMerge`/`AcceptDelivery` (`crates/domain-rules/src/rules.rs::apply`),
  `ClaimMergeAuthorization` (`crates/domain-rules/src/rules.rs::apply`), `ObserveMergeAttempt` (`crates/domain-rules/src/rules.rs::apply`), `ObservePrState`
  (Confirmed), `invalidate`/`invalidate_feedback` (`crates/domain-rules/src/rules/delivery_rules.rs::invalidate_feedback`, set `valid=false`).
- **Source of truth**: the authorizations table in `domain.db`. **Copies and derivatives**: `Merger.pressed` (memory).

| From | Event [guard] | To |
|---|---|---|
| none | `AcceptDelivery` (user) / `AuthorizeMerge` (user, or system for auto-merge) | Unclaimed, valid |
| Unclaimed, or Claimed/Uncertain with `claimed_by` | `ClaimMergeAuthorization` (system only) [task active, no pending answer, valid, PR Open and local head = remote head = authorized head, base verified and equal, `stack_ready_for_merge`] | Claimed, `claimed_by=None` |
| Claimed without `claimed_by` | `ClaimMergeAuthorization` | **rejected** `delivery_uncertain` |
| Claimed/Uncertain | `ObserveMergeAttempt` Uncertain/Failed | that state |
| Claimed/Uncertain | `ObservePrState` Merged at the authorized head | Confirmed |
| Claimed/Uncertain | watcher sees Closed, Merged at another head, or Open with another head | Failed (`crates/engine-github/src/domain_github.rs::apply`) |
| any | new head, feedback on the PR, `ReplacePresentation`, ... | `valid=false` (the attempt state does not change) |

- **Terminals**: Confirmed and Failed. Nothing reopens them; a new button press creates another authorization.
- **Uncertain**: no production code writes it today (only the guards accept it). It is a dead state.
- **Persistence and restart**: Claimed survives. After a restart `Merger::step` does not claim again and calls
  `gh pr merge` again (`crates/engine-github/src/domain_merges.rs::step`). This is idempotent because GitHub answers "already merged" or the PR
  is in the queue.

### M-GH-3 · Merge loop (`domain_merges::Merger`)

```toml state-machine
id = "M-GH-3"
code = ["crates/engine-github/src/domain_merges.rs::Merger", "crates/engine-github/src/merge_queue.rs::Runs", "crates/engine-github/src/domain_merges.rs::due", "crates/engine-github/src/domain_merges.rs::run", "crates/engine-ports/src/github.rs::MergeState"]
truth = ["memory", "sqlite:branch_update"]
```

- **Kind**: implicit, in memory. **Defined in**: `domain_merges.rs` and `merge_queue.rs`. `due(state)` (`due`) lists the PRs
  the user accepted, in the order of the revision of their merge authorization (`MergeAuthorization::at_revision`), and the
  loop looks at one only when no PR accepted before it overlaps it: two PRs overlap when a component one changes is the
  same as, or depends on, a component the other changes (`merge_queue::Touched`, read from the Probata project: the marks
  of a changed file, the specs folder it is in and what the checks read, cached per PR and head). A PR with a file nothing
  places, or whose changes cannot be read, overlaps every other. Per
  PR it keeps `waited`, `transient` (retries 30 s x 2^n, 6 attempts), `updates` (the failed tries of bringing it up to date, with what was seen
  then: the next one starts only when the authorization, the tip of the base, the end of the checks or GitHub answering
  again differ, never by time, 6 attempts; `update_tries.rs`, shown on the task through `FailedUpdates`), `trouble`/`merge_trouble` (plus a problem card),
  `queued` (GitHub's merge queue), `action` (the "act on the checks" card), `pressed`, `bypass_refused` and
  `replayed_at` (the head of each undecided PR that needs no more replay)
  (`crates/engine-github/src/domain_merges.rs::merge_retry_wait`), and `runs` (`merge_queue::Runs`): at most one job
  per PR, started when its update left tests without a result or results the remote lacks, whose result is looked at on a later round. All jobs of the daemon share one lock (a `Mutex` of the
  `Merger`), so only one job runs at a time. Forgetting a PR (merged, closed, replaced head) abandons its job: a job
  still waiting for the lock never starts, and one whose tests already started runs to its end, as its program cannot be
  called back, and its result is dropped.
- **Source of truth**: the domain for "what is due" and for the order of acceptance (it survives a restart); GitHub for the real state; everything else is lost on restart.
- **Events and steps**: every domain commit wakes the loop (`domain.subscribe()`), or the pause (`poll`=60 s, or the
  nearest retry). Steps of `step` (`crates/engine-github/src/domain_merges.rs::step`): read state; Merged: record; Closed or Open with another
  head: `Settled` **without recording anything**; conflict or failed checks: `hand_back` (system `Conflicts` feedback);
  checks that ask for action: card; pending/required checks: wait, or skip them if the user authorized and GitHub allows
  skipping; bring the accepted PR up to date with its base, always (M-GH-14), and then either run the tests the ledger
  lacks at that head (the job above, `Wait` while it runs; a test that failed or ran out of time goes back
  to the node, and a run that left no result starts again at once, 3 runs in all at that head, before it does (`without_result`, in memory); the results stay in `refs/probata/ledger`, so nothing is committed or pushed), share again the results the
  remote lacks (6 tries, then back to the node) or hand the expired judgments back;
  authorize (auto-merge) and claim; `still_due` right before `ready` and before `merge`; `merge` or
  `merge_bypassing`, naming the head Alondra checked so GitHub refuses a head pushed after it; `confirm` (Merged: record; otherwise `queued`).
- **Before the due PRs** (`replay_undecided`): a delivered PR the user has not decided on, with something merged below
  it, is replayed onto the default branch (M-GH-14) and then retargeted to it. This is the only update an undecided PR gets:
  one merely behind its base, or conflicting only in derived files, stays as the node pushed it. Expired ledger entries go
  back to the node; a conflict, a declined replay or nothing to replay is noted in `replayed_at` and at most the base moves.
- **Stacked PRs** (`replayed`): a due PR whose lower one merged is replayed before it is retargeted. Every entry the replay
  expired, suites too, goes back to the node. A conflict moves the base first and hands the PR back with the files and,
  when known, the `git rebase --onto` that keeps only its own commits.
- **Rejected**: a command the domain rejects is logged and the step stays in `Wait` (`recorded`, `ask_action`).
- **Since G7**: Closed or Open at another head is recorded before `Settled` (F-GH-9); a required review
  (`Status.review_required`) waits with one card (`review`, F-GH-7), unless GitHub lets the administrator merge past
  it: then the card goes and the merger merges with `merge_bypassing`; GitHub's rate limit (`GhFailure::RateLimited`)
  waits and never counts toward a card or a hand-back (F-GH-8).
- **Concurrency**: one loop only (the `Merger` in `crates/daemon-server/src/views/actions.rs::a_second_merge_while_the_checks_wait_makes_the_merger_look_at_the_pr_at_once` is test-only). `still_due` is evaluated with no
  `await` between it and `gh pr merge`; a cancellation that arrives during the `gh` call cannot be avoided.
- **Persistence and restart**: `queued`, `runs` and the cached components are lost. A PR already in GitHub's merge queue goes through checks and
  `gh pr merge` again (which GitHub resolves). The retry counters are lost (6 attempts again). Tests that were running run
  again at the head the PR is at; the order of acceptance is read again from the domain.

### M-GH-4 · Open PR of a closed task (`OpenPrPending`, table `task_open_prs`)

```toml state-machine
id = "M-GH-4"
code = ["crates/domain-model/src/model.rs::OpenPrPending", "crates/domain-model/src/checks/open_pr.rs", "crates/engine-github/src/domain_github.rs::reconcile"]
truth = ["sqlite:task_open_prs"]
states = "crates/domain-model/src/model.rs::OpenPrPending"
variants = ["Deliver", "Close"]
```

- **Kind**: explicit. **Defined in**: `crates/domain-model/src/model.rs::OpenPrPending` (`Option<OpenPrPending>` with `Deliver{result}` /
  `Close{comment}`); rules in `rules/open_pr.rs`. Effectors in `crates/engine-github/src/domain_github.rs::deliver_held` (`reconcile`, `deliver_held`,
  `settle_status`) and their in-memory bookkeeping `ObservationFailures` (failed reads, rejected closes with doubled
  wait, cards). Since the GitHub reads change, the watcher follows only `crates/engine-ports/src/github.rs::followed`: the open
  PRs of tasks not `over()`, and those `owed` (this machine) a close or a delivery; a task that ended owing nothing is
  never read again. It reads them with one `observe_many` per repository and round, and a rate limit (M-GH-15) ends the
  round with nothing counted. The card «cannot read PR» closes on the first good read whenever it is open in the
  domain, also one an earlier run raised (`ObservationFailures::recovered`).
- **States**: None -> `Close` (any cancellation of a task with an open PR it has not delivered, by the user, the
  orchestrator or Alondra, `close_task`; decision `a-cancelled-task-closes-its-open-pull-request`) / `Deliver`
  (`AdoptOpenPr`, an unread delivery held by `hold_unvalidated_delivery`, or the user's `review-as-is` on a stopped
  task, `Deliver{unvalidated: true}`). A PR the task delivered stays with the user: only the user's cancel ends it. `Close` -> None when the PR stops being open (`ObservePrState`, `crates/domain-rules/src/rules.rs::apply`),
  when another task takes the PR (`RegisterPr`, `crates/domain-rules/src/rules.rs::apply`) or on reopen (`ReopenTask`, `crates/domain-rules/src/rules.rs::apply`).
  `Deliver` -> None with `SettleOpenPr` (Closed: `cancel`; Open/Merged: `OpenPrDelivery` delivery card).
- **Effects**: `observer.close(...)` (comment plus close on GitHub) from `reconcile` when the PR is still Open and the
  snapshot says `Close` (`crates/engine-github/src/domain_github.rs::reconcile`). See F-GH-1. Since G7 a close GitHub accepted is recorded as
  `Closed` at once, which ends the `Close`: Alondra closes a cancelled task's PR once.
- **Persistence and restart**: the pending value lives in SQLite; the failure counters and the doubled wait are lost
  (the attempt is repeated).

### M-GH-15 · GitHub's rate-limit pause (`GithubPause`)

```toml state-machine
id = "M-GH-15"
code = ["crates/engine-ports/src/github_limit.rs::GithubPause", "crates/engine-ports/src/github_limit.rs::RateLimit", "crates/engine-ports/src/github_limit.rs::Budget", "crates/github-gh/src/cli.rs::GhCli", "crates/github-gh/src/prs.rs::view", "crates/engine-github/src/domain_github.rs::run", "crates/engine-github/src/domain_github.rs::end_waits", "crates/daemon-server/src/client_routes/pr_details.rs::catch_up_task"]
truth = ["memory"]
```

- **Kind**: implicit, in memory, one per daemon (`github_limit::daemon_pause`): every `GhCli::new` shares it, because
  the Mac's one GitHub account answers all of them. A `GhCli::at` of a test has a pause of its own.
- **States**: one hold per `Hold` (`Every`, or `Budget` of `Rest`, `Graphql`, `Search`, `Other`), each free or held
  until its `t`, with the refusals without a time per hold (their count, when the last wait ends and how long it was). An answer refused for a limit (`RateLimit::of`:
  HTTP 200 or 403/429 with `x-ratelimit-remaining: 0` and no data, a `RATE_LIMITED` error, or 403/429 with `retry-after`
  or the secondary message) holds, in `GithubPause::refused`, its own budget for a primary limit (the one
  `x-ratelimit-resource` names, else the one the call spends, `Budget::of_command`) and `Every` for a secondary one.
  A limit with no time, secondary or only in `gh`'s words (`gh pr close`), holds for 60 s doubled per repeat of that
  hold, at most 16 min, and counts as no failure; refusals while the hold lasts count once. A hold is free again once the clock passes its `t` (`holding`
  drops it). A later refusal only moves a hold's `t` later, never earlier. The count of a hold starts again only when the
  refusal comes after a whole wait without one (`GithubPause::refused`): a call that works in between, on that budget
  or another, never resets it, so a read GitHub keeps refusing waits longer each time.
- **Effects**: `GhCli::starting` refuses a `gh` with `RateLimited` before it starts while any budget it spends is held
  or `Every` is (`Budget::spent_by`: `gh pr diff` spends GraphQL to find the pull request and REST to read its diff,
  so either holds it); the calls of the other budgets go on. `current`, and through it `PrObserver::limited`,
  `Gh::limited` and `PrView::limited`, is the GraphQL or `Every` hold, the one the reads of pull requests wait for: the
  watcher's round returns at once (`reconcile` asks `PrObserver::limited`) and `run` wakes at its `t`
  (`until_github_answers`); the merger waits (M-GH-3); the merge verdicts' loop (`domain_verdicts::run`) keeps the
  refused limit in `Rounds.held`, asks nothing while it holds, keeps every recorded verdict and owes a full round to
  the first event after `t`; the header's `Status.github_limit` line shows that `t` (no card, no push), so a REST-only
  hold shows no line. A final delivery whose pull request read is held (`pr_details.rs` `catch_up_task`) is first read
  over REST, which has a budget of its own (`PrViewObserver::observe` asks `PrView::view_over_rest`, `GhCli::view_over_rest`
  in `crates/github-gh/src/prs.rs`), and is refused with `github_unreachable`, naming GitHub's rate limit and the time it
  reads again, only when that read fails too, or when the limit still holds something else it is judged on: the base
  branch its commit is compared with, the review of its public content, or a pull request its node opened and nobody
  read yet. That refusal (`held_back` in `pr_details.rs`), and no other failure of GitHub, records the task's wait for
  GitHub (`RecordGithubWait`, M-CARDS-11) and tells the node to end its turn.
- **End of the waits it caused**: the watcher reads every tracked pull request of a waiting task, whatever its recorded
  state (`held_back` in `crates/engine-github/src/domain_github.rs`), so a round has something to read even when that
  pull request reads as closed. The first round in which GitHub answers for any pull request, a missing one or one
  only noted as opened included, ends the waits recorded before that round (`end_waits`, `EndGithubWait`); a round
  refused for the limit, one whose limit began while it read, one with nothing to read and one where every read failed
  otherwise keep them.
- **Source of truth**: GitHub's refused answer itself, never its rate-limit endpoint (which can report another counter).
  `t` counts from GitHub's `Date`, so a Mac clock that is off does not move it.
- **Persistence and restart**: the pause is lost on restart, the waits of the tasks are not (`task_github_waits`); the first call of each held budget after it is refused again and holds
  that budget until the same `t`. One call per budget, at most, is the cost.
- **Concurrency**: one mutex; each holder changes the pause in one assignment, so a panic leaves it consistent
  (`lock_or_recover`).

### M-GH-16 · News of a pull request's checks (`ObservedChecks`, table `pr_checks`)

```toml state-machine
id = "M-GH-16"
code = ["crates/domain-model/src/finished_checks.rs::observe_checks", "crates/domain-model/src/finished_checks.rs::tell_finished_checks", "crates/domain-model/src/finished_checks.rs::tell_checks_as_the_turn_ends", "crates/engine-github/src/domain_github.rs::note_checks"]
truth = ["sqlite:pr_checks"]
states = "crates/domain-model/src/finished_checks.rs::ChecksNews"
variants = ["Nothing", "Owed", "Told", "Dropped"]
initial = ["Nothing", "Owed"]
terminals = ["Told", "Dropped"]
transitions = ["Nothing -> Owed", "Owed -> Told", "Owed -> Dropped", "Owed -> Nothing", "Told -> Nothing", "Told -> Owed", "Dropped -> Nothing", "Dropped -> Owed"]
```

- **Kind**: explicit, product. The node of a task hears once that the checks of its open pull
  request finished, so nobody has to ask GitHub in a loop and the task never rests with its checks
  finished and its pull request not presented.
- **Components**: per pull request, the `head` read, the `run` of its checks (`Running`, which also
  covers a commit no check has reported on, or `Finished{failed, optional}`) and the `news`.
- **Moves**:

| From | Event [guard] | Result |
|---|---|---|
| any | `ObservePrChecks` `Running` [the pull request is open at that head] | `Nothing` |
| any | `ObservePrChecks` `Finished` [another head, `Running` before, or another set of failed checks] | `Owed` |
| any | `ObservePrChecks` `Finished` with the same failed checks at the same head | unchanged: the same end is told once, also when which of them are required changed |
| `Owed` | any command [the pull request left that head, is no longer open, is presented, or its task ended] | `Dropped` |
| `Owed` | any command [the task has nothing in hand and its node rests] | `Told`: the node gets one input with every end it is owed |
| `Owed` | any command that tells the node something [nothing in hand] | `Told`: that same input says it |
| `Owed` | the turn ends and leaves nothing in hand | `Told`: the node goes on with it, and the turn is not counted as empty |
| `Owed` | a change of role to the implementer is owed and has not started | `Told`: its packet says it (`stage_packet::stage_packet`) |
| `Owed` | a turn, a command, a validation, a card, a wait or a pause of the task | stays `Owed` until the step that ends it |

- **Engine**: the watcher of pull requests reads the checks with everything else of each round
  (`PrFacts.checks_run`) and records only what changed. When some failed it asks GitHub which ones the
  base requires (`PrObserver::verdict_of`), by the rule the merge uses: a rate limit leaves the end for
  the next round, and any other refusal counts every failure. A check that was cancelled, went stale
  or asks for someone's approval did not fail.
- **Steps nobody takes**: a task whose step of Alondra ended without being done, or that Alondra finds
  at its start with nothing on its way to it, is told once what it lacks
  (`DomainState::wake_tasks_left_alone`). While the checks of its pull request at its last commit are
  unread, reading them is the step under way.
- **Row**: while a told failure still holds, the row of the task says «CI failing on #7» and who fixes
  it (`crates/views/src/task_state.rs::failing_checks_line`).
- **Persistence and restart**: one row of `pr_checks` per pull request, written by the commit that
  changes it. What finished while Alondra was stopped is recorded on its first read; what was told is
  never told again.

### M-GH-5 · PRs seen opening and not yet read (`Task.opened_prs`)

```toml state-machine
id = "M-GH-5"
code = ["crates/domain-model/src/model.rs::Task"]
truth = ["derived"]
```

- **Kind**: implicit. A set on the task (column `opened_prs` of `task_relations`). `NotePrOpened` adds a PR if it is not
  registered and the task is not terminal; `RecordOpenedPr` removes it and registers/observes it; `RegisterPr` removes
  it. Read on every watcher round (`read_opened`) and on delivery (`catch_up_task`). A PR with no known merge methods
  stays waiting (the log says so; delivery waits).
- **Since #537** (at `68770a298`): the only writer of `NotePrOpened` is `catch_up_task` at a final delivery, which
  notes GitHub's open PR of each open worktree branch of the task (`crates/engine-github/src/domain_github.rs::catch_up_task`);
  `NotePrChanges` (a successful `gh pr close`) re-notes the task's open registered PRs for a fresh read
  (`crates/domain-rules/src/rules.rs::apply`). The providers no longer read `gh pr create` or its output
  (`ObservedFact::PullRequestOpened`/`PullRequestNotNamed` and `runs_gh_pr_create` are gone), and
  `AskToRegisterPr` is kept only so older journals read and does nothing (`domain-model/src/rules.rs`). A one-time upgrade
  (`crates/store-sqlite/src/repository.rs::load_rows`, marker table `pr_notes_from_github`) drops every note that is not a
  registered PR of its task, freeing deliveries a phantom PR held. States and guards are otherwise unchanged:
  `NotePrOpened` only for an unknown PR of a non-terminal task (`crates/store-sqlite/src/repository.rs`); `RecordOpenedPr` removes the note
  and registers or observes the PR, refused with `pr_owned_by_other_task` when another task registered it meanwhile
  (`crates/store-sqlite/src/repository.rs`, owner check `crates/store-sqlite/src/repository.rs`, see H-GH-6); a final delivery is refused with `pr_being_read` while any note is left (`crates/store-sqlite/src/repository.rs`).

### M-GH-6 · Stacked PRs (`Task.stack`, table `task_stacks`, `stack_readiness`)

```toml state-machine
id = "M-GH-6"
code = ["crates/domain-model/src/model.rs::StackDependency", "crates/domain-model/src/model.rs::StackReadiness"]
truth = ["sqlite:task_stacks", "sqlite:stack_readiness"]
```

- **Kind**: composite. `Task.stack {upstream_task, presentation_id, pr_id, head}` + `StackReadiness{ready}` published by
  the upstream node (`PublishStackReadiness`) + the state of the upstream PR. `stack_ready` (start/due) and
  `stack_ready_for_merge` (claim/merge: upstream PR Merged at that head and equal bases) in `crates/domain-model/src/checks.rs::stack_ready_for_merge`.
- When the upstream PR is merged, the merger replays the PR above it onto the default branch, retargets it
  (`retarget_stack`, `retarget_sibling`, `move_onto`, `crates/engine-github/src/domain_merges.rs::move_onto`) and
  rereads the state before merging it. A replay that conflicts is retargeted and handed back.
- A replayed head moves `Task.stack.head` and `StackReadiness.head` with it
  (`crates/domain-model/src/branch_refreshes.rs::move_to_head`).
- `invalidate_feedback` sets `ready=false`. No new findings: the guards reread GitHub and the domain at every step.

### M-GH-7 · Hourly sweep of PRs without an owner (`open_pr_sweep`)

```toml state-machine
id = "M-GH-7"
code = ["crates/engine-github/src/open_pr_sweep.rs::sweep", "crates/engine-github/src/open_pr_sweep.rs::run"]
truth = ["derived"]
```

- **Kind**: implicit, no state of its own. Every hour (first run after 5 minutes) it looks for the user's open PRs in
  repos of the projects folder. For each PR registered by a terminal task with no pending `Close` and whose branch does
  not belong to a live task (`worktree-<id>`): `ClosePrOfCancelledTask` if the task is cancelled, otherwise
  `AdoptOpenPr` (reopens the task and its delivery) (`crates/engine-github/src/open_pr_sweep.rs::sweep`). The domain revalidates both
  (`crates/domain-rules/src/rules/open_pr.rs::close_pr_of_cancelled_task`, `crates/domain-rules/src/rules.rs::apply`). Since G7 (the user's decision of 2026-11-22) a cancelled task's
  PR whose record Alondra holds closed was reopened by someone: the sweep adopts it (the user gets it as an open PR)
  and `ClosePrOfCancelledTask` refuses it, so it is never closed a second time. `ClosePrOfCancelledTask` is left for
  a record still `Open` with nothing closing it, which only an older build leaves.

### M-GH-8 · Worktree record of a task (`task_worktree_records`, `task_worktrees`, `task_unchecked_worktrees`, `worktree_storage`)

```toml state-machine
id = "M-GH-8"
code = ["crates/domain-model/src/model.rs::TaskWorktree", "crates/engine-worktrees/src/task_worktrees.rs"]
truth = ["sqlite:task_worktree_records", "sqlite:task_worktrees", "sqlite:task_unchecked_worktrees", "sqlite:worktree_storage", "sqlite:worktree_moves"]
```

- **Kind**: explicit per worktree. **Defined in**: `crates/domain-model/src/model.rs::TaskWorktree` (`TaskWorktree {origin: Task|Inherited|Subagent|Entered,
  branch, discard, end: None|Removed|KeptByUser|UsersOwn|HandedOver|ReleasedWhileIdle|LeftLocked}`), CHECK in `crates/store-sqlite/src/lib.rs::TASK_WORKTREE_RECORDS`.
  Commands `RecordTaskWorktree`, `ReleaseTaskWorktree`, `MoveTaskWorktree`, `ConfirmCleanup{discard}`.
- **Moved**: while no agent process has the task (no node, or a released host) and no command of it runs, a worktree
  outside the configured folder moves into it (`crates/engine-sdk/src/worktree_moves.rs::pass`,
  `crates/engine-worktrees/src/relocation.rs::relocate`). `MoveTaskWorktree` ends the old record as `Removed` and opens
  the new path with the same origin, branch, `discard` and `end`; the same transaction changes `task_worktrees`,
  `inherited_worktrees`, the launch plans and the launch queue, and adds the move to `worktree_moves`, whose
  `original_deleted` is 0 until the original is gone (`crates/store-sqlite/src/worktree_moves.rs::record`). The rules
  refuse it while a node has a host. A failure is kept in memory with the task as it was, and tried again once the task,
  its lifecycle or the folder is another. A release, a restore, a close and a move of one task never interleave: each
  holds `crates/engine-worktrees/src/relocation.rs::in_place`.
- **Released while idle**: an open task that comes to wait with no agent process, and each waiting task at the daemon's
  start (`crates/engine-sdk/src/engine.rs::release_waiting_worktrees`, `waits_without_agent`, run by
  `crates/engine-sdk/src/task_closer.rs::release_waiting` on each closer pass, and by `release_while_paused` in
  `crates/engine-sdk/src/sdk_owner.rs` after a pause), gets `ReleasedWhileIdle` for each worktree with no work of its own
  (M-GH-9) (`crates/engine-worktrees/src/idle_worktrees.rs::release`); the rules refuse it for a task that is over or
  ending. It is refused too while a command the node handed over with `run_command` runs there, or ended and the node
  may not have read how (`crates/domain-model/src/lifecycle.rs::commands_use_worktree`, derived from the task's
  `command_runs`, its journal and the outbox, and asked again right before the deletion). It is refused as well
  while approved specs are owed to that folder, and while another program locks it with `git worktree lock`: its
  record stays open, and the next look (the task comes to wait again, or the daemon starts) releases it once the lock
  is gone. Nor does it go while Alondra updates the task's pull request or runs the tests that left expired in it
  (`crates/engine-ports/src/branch_refresh.rs::use_worktree`): that look does not count, and the next pass of the closer releases it. The release stops if the
  task's execution changes while git is read, or if the next input of a node
  that is not paused holds a slot. A task whose node was released
  (`Task.released`) and one whose next input waits for a slot (`Task::queued`) count as waiting while the daemon runs. The branch it was on is recorded first,
  the folder goes, the branch stays, and the log names the folder, the task and the reason. What a deletion cut short
  left is deleted by the next one. `idle_worktrees::restore` makes the folder again at the same path on that branch,
  or from the default branch when the branch is gone (the new session is told), before a launch or an input
  (`crates/engine-sdk/src/sdk_owner/session_recovery.rs::before_launch`, `crates/engine-sdk/src/sdk_owner.rs::restore_released`,
  `crates/engine-sdk/src/spec_writes.rs::restore_folders` before the approved specs of a resting task are written,
  `crates/engine-github/src/branch_refresh_flow.rs::update` before a pull request that conflicts is brought up to date,
  `crates/engine-github/src/domain_merges.rs::start_job` before the tests an update left expired run,
  `crates/daemon-engine/src/domain_orchestrator_tools.rs::launch_guarded`), and records it again with
  `RecordTaskWorktree` (`end` back to None). The close moves it to `Removed`. A release and a restore never
  interleave: both hold `crates/engine-worktrees/src/idle_worktrees.rs::IDLE_WORKTREES`. The tasks already looked at are kept in memory only
  while they wait; a restart looks at all of them again, so a release cut before its record is finished then or the
  folder is made again before the next turn.
- **Broken**: a folder that is there and is no worktree (a build made a released one again, or its `.git` was lost) is
  no state of the record: it is read from the disk each time (`crates/system/src/broken_worktree.rs::is_broken`), only
  where Alondra keeps task worktrees. `restore` and the launch check make it whole at its path, and its files are kept
  beside it, in `.<name>.leftover`, while git makes the worktree. That folder is the only mark of a repair cut short: the
  next launch finds it and finishes. The store keeps the open record of such a folder
  (`crates/store-sqlite/src/repository.rs::never_a_worktree`).
- **Reported while git cannot run**: a worktree a hook reports while `git` cannot run is kept in
  `task_unchecked_worktrees` (task -> path) instead of being dropped, and the close checks it with git like any other
  path of the task (`crates/store-sqlite/src/owner.rs::keep_unchecked_worktree`,
  `crates/engine-worktrees/src/task_worktrees.rs::record_unchecked`).
- **Source of truth**: the disk and `git worktree list`. **Copies and derivatives**: the domain record, and
  **`task_worktrees` (task -> launch folder), which is never deleted** (there is no `DELETE FROM task_worktrees` in the
  repo) and is used to relaunch in the same folder and in the sweeps of cancelled tasks. The two can diverge: the record
  says `HandedOver` or `Removed` while `task_worktrees` still names the folder (see F-GH-3).
- **Events**: launch (`set_task_worktree` + `RecordTaskWorktree Task`, `crates/engine-kernel-api/src/domain_runtime.rs::set_task_worktree` and
  `store-sqlite/owner.rs`), `PostToolUse` hook of EnterWorktree/isolated subagent (`crates/engine-worktrees/src/task_worktrees.rs::made_by_tool`),
  recovery of the provider's notes on close (`recover_noted`, `recover_noted`), inheritance (`heir`, `heir`).
- **Left locked**: a recorded worktree another program locked (`git worktree lock`) when its task ended. The rules take
  `LeftLocked` only for a task that is over or ending; it is not an open record, so it never holds the end of the node.
  It is not final: a later release moves it to any other end but `ReleasedWhileIdle` (M-GH-10).
- **Taken for the user's** (`UsersOwn`): nothing showed that Alondra or an agent made it. It is not final either: a later
  release that can show an agent made it moves it to `Removed`, `KeptByUser`, `LeftLocked` or `HandedOver`, never to
  `ReleasedWhileIdle` (M-GH-10).
- **Terminals**: `end` does not go back to None except through a new `RecordTaskWorktree`.
- **Invariants**: assumed: "a worktree with `end=None` exists and belongs to a task". `release_all` / the close
  enforces it, and the store's load reads an open record of an ended task whose folder no longer exists as `Removed`
  (`crates/store-sqlite/src/repository.rs::load_rows`), so a folder deleted outside Alondra never leaves an ended task holding it.

### M-GH-9 · Deleting a worktree on disk and its branch (`crates/system/src/worktree.rs`)

```toml state-machine
id = "M-GH-9"
code = ["crates/system/src/worktree.rs::discard_worktree", "crates/system/src/worktree.rs::release_task_worktree", "crates/system/src/worktree.rs::lock", "crates/system/src/worktree.rs::unlock", "crates/engine-worktrees/src/ended_worktrees.rs::lock_open"]
truth = ["derived"]
```

- **Kind**: implicit in the file system. Folder -> `.<task>.removing` next to it (same volume) -> deleted. A cut-short
  delete resumes from the trash (`release`, `crates/system/src/worktree.rs::release`). For links from `.claude/worktrees` to another volume,
  the target is deleted only if it is a worktree of the same repo (`release_linked`).
- **Own work of a waiting or unheld worktree** (`crates/system/src/worktree.rs::own_work`): uncommitted or untracked
  files, or commits that neither a remote nor the default branch has, in it or in a worktree nested inside it; a detached
  HEAD counts as one. A folder with any is not released or removed.
- **Guards for "unsaved work"**: `unsaved` = uncommitted files (`status --porcelain --untracked-files=all`) + HEAD commits
  that no remote has, **except** if the repo has no remote (`LocalHome::NoRemote`, counts 0) or HEAD is already in the
  local default branch (`crates/system/src/worktree.rs::LocalHome`, `unsaved`). Files ignored by git do not count.
- **Branch (PR #503)**: after `Removed`, `release_finished_worktree` deletes `worktree-<folder>` with `git branch -D` if
  the task has **any** merged PR (`merged_pr(task)`, `crates/domain-model/src/checks.rs::merged_pr`) or if the branch is already in the local default
  branch (`crates/system/src/worktree.rs::release_finished_worktree`). `discard_worktree` (cancelled tasks) deletes it only if it is on a remote or in the
  default branch (`delete_saved_branch`, `delete_saved_branch`). See F-GH-4.
- **Lock (`open-task-lock`)**: a task checkout is made locked (`git worktree add --lock --reason "Alondra task <id> is open"`),
  and `lock_open` (`crates/engine-worktrees/src/ended_worktrees.rs::lock_open`, from the closer's start-up pass) locks at each daemon start the checkouts of open tasks
  made before the lock. `unlock` (`crates/system/src/worktree.rs::unlock`) runs before the folder is set aside to delete, and it only lifts a lock whose
  reason is Alondra's (`locked_by_alondra`), never one someone else put. `forget_missing` forgets git's record of a missing
  worktree when it is unlocked or Alondra's lock holds it, never one locked by anything else.
- **Callers**: `release_all`/`settle`/`sweep` (`ended_worktrees.rs`), reached from `finish_unattended`, `finish_with_worktree`
  and `leave` (`task_closer.rs`), and `sweep_shells`.

### M-GH-10 · Worktrees of ended tasks and their card (`ended_worktrees.rs`)

```toml state-machine
id = "M-GH-10"
code = ["crates/engine-worktrees/src/ended_worktrees.rs::sweep", "crates/engine-worktrees/src/ended_worktrees.rs::release_all", "crates/engine-worktrees/src/ended_worktrees.rs::remove_orphans"]
truth = ["derived", "sqlite:pr_branches", "file:unrecorded-worktrees.json"]
```

- **Kind**: composite. A worktree x its record's end x the system card `DiscardWorktrees` (one per task; open, answered
  «discard» / «keep», or withdrawn; older releases raised one for several tasks, answered by ticking).
- `release_all` (every end of a task, and leaving its session open): candidates are the open records, the launch folder
  and the worktrees git lists in the projects that are the task's by folder name or by the head branch of one of its PRs
  (`pr_branches`, written from each confirmed read of a PR; a lost row only means that worktree is not found by branch).
  Never a main checkout, one locked by anything but Alondra's own open-task lock (`list()` takes those as candidates), nor
  another live task's. Nothing unsaved (`held`: uncommitted files, commits no remote has, saved if at or before a merged PR's
  head) -> unlocked, then removed. Otherwise the worktree is unlocked (it is the user's now), `KeptByUser` and one card per task.
- **Outside Alondra's folders** (neither under `.claude/worktrees/` nor in a folder whose `.alondra-repository.json` names
  its own repository): a recorded worktree is the agent's when some task recorded it as `Entered` or `Subagent` and git
  made it, by the birth time of its folder in `<repository>/.git/worktrees/`, after that task was created and, once that
  task is over, before its end (`made_by_an_agent`, from `task_history`). It is then released like any other, its branch
  kept. Without that proof, or without a date, it ends `UsersOwn` and is not touched; a main checkout and a link never have
  one.
- **Locked by another program**: a recorded worktree another open task works in is `HandedOver`, locked or not. Otherwise,
  while the lock is there, the folder is not touched, its record ends `LeftLocked` with no card, and the task ends. The way
  out is the lock being gone, seen by the next `sweep` (never by a timer): nothing unsaved -> removed with its branch kept,
  `Removed`; unsaved work, whatever the node gave up before -> `KeptByUser` and a new card, even when an earlier card about
  the folder was answered, since that answer was about an earlier end; still locked -> no change. `remove_orphans` at the end of
  another task removes it too when it is unlocked and has no own work, and moves the record to `Removed`. A folder the user
  kept for a later task stays.
- `settle` (every closer pass) applies each «discard» once, only while the task is over and the record is `KeptByUser`
  or missing, and releases what an archived task still holds. A recorded end stops every later pass. A folder another program
  has locked waits, its record as it is, for the first pass that finds it unlocked; a `LeftLocked` record takes no answer.
- `remove_orphans` (from `release_all` and `sweep`) removes a worktree under `.claude/worktrees/` or the worktrees
  storage that an ended task recorded (`recorded_by_ended`) and no task holds (`held_folders`: no open task's record,
  launch folder or name, no card about it, not kept by the user, no ended task yet to release it), when it is not the
  main checkout, not locked by anyone and has no own work (M-GH-9). Its branch stays; no card is written, and only a
  `LeftLocked` record changes, to `Removed`. A removal cut short is finished by the next start.
- A worktree there that no task ever recorded is never removed. Each pass writes those down in
  `unrecorded-worktrees.json` (`crates/core/src/unrecorded_worktrees.rs`), which `alondra doctor` lists; one written down
  earlier in a repository the pass did not list stays while it is on disk and unrecorded. A lost file is rebuilt by the
  next passes and decides no removal.
- `sweep` (daemon start only, one listing per project, none when there is no task) releases what done and cancelled tasks
  still have, including records an older release marked `KeptByUser` when their session was left open (`wrap_up.node ==
  KeptByUser` and no card asked about the path) and the ones it recorded `UsersOwn` that an agent made. A folder a card asked about, or kept by the user, is left. A task
  reopened meanwhile keeps its folder: `in_use` is read again right before each removal.
- **Restart**: removal is idempotent (`.<name>.removing` is finished on the next try); a card is not raised twice for a
  path a card already covers, so a crash between the card and the record repeats only the record.

### M-GH-11 · Task close: domain wrap-up + closer bookkeeping

```toml state-machine
id = "M-GH-11"
code = ["crates/domain-model/src/model.rs::WrapUp", "crates/domain-model/src/model.rs::NodeEnd"]
truth = ["sqlite:task_wrap_ups", "sqlite:task_closings"]
```

- **Domain** (`task_wrap_ups`, `task_cleanup_turns`): `asked_at`, `cleaned_at`, `close_cancelled`, `node_end: Closed|Gone|KeptByUser|UsersOwn`, `cleanup_turn: Began|Rested` (M-LIFE-10)
  (`crates/core/src/model.rs::begin_episode`). `wrap_up_step` asks for cleanup when the delivery settles (`crates/domain-rules/src/rules/close_rules.rs::wrap_up_step`); `ConfirmCleanup`
  (`crates/domain-rules/src/rules.rs::apply`); `RecordNodeEnd` (`crates/domain-rules/src/rules.rs::apply`, requires that no worktrees are left open for Closed/Gone).
- **Closer** (`task_closings`, not domain state): `since`, `failures`, `last_error`, `next_attempt`,
  `attempted_cleaned_at`, `rm_started_at`, `ready_since`, `problem_id` (`crates/store-sqlite/src/lib.rs::TASK_CLOSINGS`). A pass runs
  every 30 s or on every commit (`crates/engine-sdk/src/task_closer.rs::sandbox`). `Due::{Cleanup, Cancelled, Unattended}` (`Due`; `Cancelled` covers cancelled tasks and
  tasks ended by their merged work). Three
  failures raise a `CloseProblem` card (Retry / Leave, which releases the worktrees first and then records `KeptByUser` for the session).
- **Closing order**: check unsaved work (`leftovers`, except for cancelled tasks and those ended by merged work, whose
  unsaved work goes to the discard card) -> close the node -> `release_all` and
  the launch folder -> `RecordNodeEnd` -> delete the task scratch (`files/tasks/<id>`) -> forget the row. Before deleting,
  a copy of the state is used to test that the domain will accept the node end (`refused_end`, `refused_end`).
- **Persistence and restart**: the `task_closings` row survives; `rm_started_at` marks a cut-short `claude rm`;
  `claim_task_removal` prevents two closes at once and holds
  an accepted task with a pending user message; a cancelled task or one ended by merged work is claimed regardless.

### M-GH-12 · Work after the merge (`task_post_merge_work`, `task_post_merge_turns`, obligation `PostMerge`)

```toml state-machine
id = "M-GH-12"
code = ["crates/domain-model/src/lifecycle.rs::post_merge_owed", "crates/domain/src/lifecycle.rs::PostMergeFact"]
truth = ["sqlite:task_post_merge_work", "sqlite:task_post_merge_turns", "sqlite:post_merge_checks"]
```

- **Kind**: composite. `WrapUp.post_merge_work` + the lifecycle obligation `DrainObligation::PostMerge`
  (`crates/domain/src/lifecycle/commands.rs::transition`) + the inherited `post_merge_checks` (only read to withdraw its card).
- Declared with `DeclarePostMergeWork{reason}`. It ends **only** with a fact: `DeclarePostMergeWork` without a reason,
  `ConfirmCleanup`, end of session (`RecordNodeEnd Gone`, or the host ending, which gives a resumed session or a card to
  the user, `crates/domain/src/lifecycle/observations.rs::runtime_fact`), the user's decision on the `PostMergeProblem` card, or (since F-GH-5 was fixed) a
turn that began after the last declaration ending idle after the merge (`PostMergeEnd::TurnEnded`). There is no deadline
  (`crates/engine-sdk/src/task_closer.rs`, a documented decision). While it is owed, the task is Working ("after merge") and **holds a gate
  slot** (`holds_slot`, `crates/domain/src/lifecycle.rs::holds_slot`). See F-GH-5.

### M-GH-13 · Retention of the files folder (`files_retention.rs`; since PR #503 it also deletes)

```toml state-machine
id = "M-GH-13"
code = ["crates/engine-ports/src/files_retention.rs::sweep"]
truth = ["derived"]
```

- **Kind**: implicit, per folder. `tasks/<id>` (goes when the task is terminal; also in the closer's `finish`),
  `results/<id>` (14 days after close if its card is not in the inbox), `uploads|images|domain-v2|documents/<x>` (30 days
  from last modification if no open card, card of an open task, or document names them), and **any other top-level
  entry** ("without owner", 30 days). Hourly pass in `engine-kernel/src/retention.rs`.
- **Specs and validations**: `References::of` also reads `Task.specs` and `Task.validation`, which
  name the copies of mockups and evidence captures: while the task is open they stay, and afterwards
  they stay as long as its spec and delivery cards keep other card files.
- **Source of ownership** (as audited; see F-GH-6): `References::of` scanned only `state.interactions` and `document_revisions`
  (`crates/engine-ports/src/files_retention.rs::References`). It does not look at requests, task entries or the PR image cache. See F-GH-6.
- There is no lock with whoever writes in those folders; it decides from a state snapshot and mtime.

### M-GH-14 · Update of a delivered pull request's branch (`branch_refreshes`, `branch_refresh_flow.rs`)

```toml state-machine
id = "M-GH-14"
code = ["crates/domain-model/src/branch_refreshes.rs::BranchRefreshState", "crates/domain-rules/src/rules/branch_refresh_rules.rs::observed", "crates/engine-github/src/branch_refresh_flow.rs::bring_up_to_date"]
truth = ["sqlite:branch_refreshes"]
states = "crates/domain-model/src/branch_refreshes.rs::BranchRefreshState"
variants = ["Planned", "Pushed", "Settled", "Dropped"]
terminals = ["Settled", "Dropped"]
initial = ["Planned"]
transitions = ["Planned -> Pushed", "Planned -> Dropped", "Pushed -> Settled", "Pushed -> Dropped"]
```

- **Kind**: explicit, one record per pull request (`DomainState.branch_refreshes`, table `branch_refreshes`: `pr_id`, `from_head`,
  `to_head`, `state`). Only one record per pull request is live (`Planned` or `Pushed`); a new one replaces a terminal one.
- **Transitions**: `RecordBranchRefresh` writes `Planned` before anything is pushed. `ObservePrState` reporting `to_head`
  moves the delivery, the authorization to merge, the review decisions, the stack dependency and its readiness to it and makes the record `Pushed`; `from_head`
  again, while `Planned`, changes nothing, as the push may be in flight; any other
  head, or a closed or merged pull request, makes it `Dropped`. `SettleBranchRefresh` ends a `Pushed` record once what the
  new head left expired is known. `DropBranchRefresh` ends a `Planned` one whose push failed.
- **Flow** (`bring_up_to_date`, `restack_onto`): for an accepted pull request (a presented one is left as the node pushed it)
  that is not stacked and targets the default branch, when it clashes with what that branch gained (`Merger::clear_of_main`)
  or merging it would leave something to validate (`Merger::merges_whole`: read by `SpecWorktrees::probata_merge` in a
  temporary folder with nothing checked out, and kept in memory for the two heads), or one whose lower pull request merged, replayed onto it; plan
  (`Planned::UpToDate` when the branch already holds the base), record, push with a lease, read GitHub, settle with
  `Outcome::Settled { updated, owed }`. One caller at a time per pull request (`branch_update_claims`): another one waits for
  its next round. Nothing expired lets the merge go on at that head; after bringing an accepted pull request up to date an
  expired test is run by Alondra (M-GH-3) and an expired judgment goes back to the node alone, while after a replay of a
  stack every expired entry goes back to the node; a ledger Alondra updated and cannot read (`Unreadable`) goes back to the
  node; a conflict that is not derived is handed back as before. When the update is declined (`Declined`: stacked on an open
  pull request, other base, dirty or moved worktree, planning or push failure) nothing changed and the merge loop goes on with
  the pull request as the node pushed it.
- **Persistence and restart**: the record survives. A `Planned` record is resolved by reading GitHub: the head is `to_head`
  (pushed before the stop) or it is not, and then git is asked where the branch is on the remote. At `to_head` the record waits
  for GitHub to report the push; at another head it is dropped, and a new attempt may follow; a remote that does not answer is
  asked again the next round. A `Pushed` one is settled. Nothing decides by time.
  A replay writes `refs/remotes/alondra-replaced/<head>` before it pushes, so a stop in between never leaves the
  published commits counted as unpushed work.
- **Where the new head is read**: in the worktree the task holds for that pull request (`folder_of`: the one on its branch,
  at its head or at `from_head`, or else the task's own; never the main checkout), as Probata reads a commit only where it is checked out. Before the reading, that worktree and
  its branch move to `to_head` when it is clean at `from_head` (`BranchRefresher::follow`), so a stop between the push and the
  move changes nothing. One with uncommitted changes or at another commit stays as it is; if the new head cannot be read then,
  the pull request goes back to the node with which files are not committed or where the worktree is.
- **Released folder**: the folder Alondra released while the task waited is made again (`restore_idle`) to update a pull request
  that conflicts, or to run the tests an update left expired (`start_job`), and stays while an update is being built, while its
  record is live, also after a restart, and while those tests run (`Claims::use_worktree`). Without a folder those tests cannot
  run, and the pull request goes back to the node (`left_by_the_update` tells what is owed once the folder is gone).

### Findings

#### F-GH-1 · The watcher closes on GitHub the PR of a task the user just reopened (or that another task just took)
**Status**: FIXED in G7 (PR #606). Two parts:
- *The watcher's stale snapshot* no longer happens on `main` at `93dbd23c8`: since #590 (`9c599b4dc`) `reconcile`
  reads `domain.state()` after each PR's GitHub read, so a reopen or a move during the reads of the PRs before it is
  seen. Test `domain_github::tests::the_watcher_reads_the_task_again_before_closing_its_pr` (the minimal sequence
  below: the reopen runs inside the read of the PR read first) passes on `93dbd23c8` unchanged; it stays as a
  regression test. No code change for this part.
- *Closed once, then the user's* (the user's decision of 2026-11-22) did not hold on `93dbd23c8`: the hourly sweep
  (M-GH-7) sent `ClosePrOfCancelledTask` for a cancelled task's PR that Alondra had closed and the user reopened, and
  the watcher closed it again within the next round; and a close GitHub accepted counted only once a read after it
  succeeded, so a failed read left the `Close` pending and a reopen before the next round was closed again. Now:
  `ClosePrOfCancelledTask` refuses (`open_pr_close`, field `pr_id`) a PR whose record is not `Open`
  (`domain-model/src/rules/open_pr.rs`), the sweep sends `AdoptOpenPr` for it, which delivers it to the user
  (`open_pr_sweep.rs`), and the watcher records a close GitHub accepted as `Closed` at once, without a read after it
  (`domain_github.rs`). Tests: `domain-model` `open_pr_close_tests::a_cancelled_tasks_pr_alondra_closed_once_and_someone_reopened_goes_to_the_user`;
  `engine-github` `open_pr_sweep::tests::a_cancelled_tasks_pr_reopened_after_alondra_closed_it_goes_to_the_user_and_is_never_closed_again`
  and `domain_github::tests::a_close_github_accepted_is_recorded_even_when_the_read_after_it_fails`. Ablation in the PR.
  The tests that asserted the old re-close (`the_sweep_closes_the_open_pr_of_a_cancelled_task_once_…`, and the
  fixtures that reached a pending close through a reopened PR) were replaced.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low-medium · **Overlap**: none in the plans of related work; the stable pull request identity work covers PR moves, not this race.
- **Invalid state/transition and broken invariant**: a live (reopened) task, or a PR with a new live owner, and the PR
  closed by Alondra with the comment "Cancelled in Alondra". It breaks "Alondra only closes the PR of a task the user
  cancelled and that is still cancelled" (`crates/domain-rules/src/rules/open_pr.rs`).
- **Evidence**:
  1. `reconcile` takes a snapshot once (`crates/engine-github/src/domain_github.rs::reconcile`) and walks all watched PRs with one network read per PR
     (`reconcile`, `observe(...).await`).
  2. The decision to close uses that snapshot: `pending(&state, &pr)` (`reconcile`), not the current state.
  3. Meanwhile `ReopenTask` sets `open_pr = None` (`crates/domain-rules/src/rules.rs::apply`) and `RegisterPr` from another task does
     `old.open_pr = None` and changes the owner (`crates/domain-rules/src/rules.rs::apply`).
  4. `observer.close(...)` closes the PR (`crates/engine-github/src/domain_github.rs::reconcile`); the next observation applies Closed to the PR, which now
     belongs to the live task (`ObservePrState`, `crates/domain-rules/src/rules.rs::apply`): a "PR closed" notice to the node.
- **Minimal sequence**: (1) The user cancels T with its PR #7 open -> `open_pr = Close`. (2) The commit wakes the watcher:
  the `pending` set grew (`crates/engine-github/src/domain_github.rs::FakeObserver`) and `reconcile` starts with snapshot S0. (3) While it reads the PRs
  before #7, the user presses "Reopen" (or the orchestrator calls `reopen_task`). (4) On reaching #7, `pending(S0)` still
  says `Close` -> `gh pr close`.
  Interleaving: the watcher thread between `domain.state()` (`reconcile`) and `observer.close` (`close`) for that PR. With N
  watched PRs the window is the sum of N reads (`gh pr view` + repo methods, up to 30 s each).
- **Impact**: the PR of a task that is still working appears closed on GitHub with "Cancelled in Alondra"; the node gets
  "PR closed" and has to reopen it; if nobody notices, the next delivery is presented on a closed PR.
- **Deterministic test and ablation**: engine with doubles (`domain_github` tests): a `FakeObserver` with a hook in
  `observe` of PR #1 that runs `ReopenTask` of T (or `RegisterPr` of T2 on #7); T cancelled by the user with #7 open.
  Today `FakeObserver.1` contains the close of #7. Expected: no close. Ablation: go back to using `pending(&state, ...)`.
- **Expected fix and files**: reread `pending(&*domain.state()?, &pr)` (and check that `pr.task_id` is still the owner)
  right before `observer.close`; better still, make the close a domain effect with its receipt (like
  `ClosePrOfCancelledTask`). File: `crates/engine-github/src/domain_github.rs`.

#### F-GH-2 · An already-answered "delete unsaved changes?" card deletes the recreated worktree of a reopened task, on every closer pass
**Class**: CONFIRMED · **Severity**: S1 · **Probability**: low · **Overlap**: none.
**Status**: FIXED in group G1 (PR #548). `settle` (then `apply_answers`) decides each worktree by the newest card that listed it, applies a «delete» answer only while the task is still `Cancelled` and the path's record is still `KeptByUser` (or the path has no record), and records `Removed`; a cancellation after a reopening asks again under a new card id; `in_use` counts the task itself while it has not ended (`crates/engine-worktrees/src/ended_worktrees.rs`, `task_worktrees.rs`). Test: `an_answered_delete_card_never_touches_the_worktree_of_the_task_reopened_after_it` (`//crates/engine-sdk:engine_sdk_engine_test`), which also cancels the reopened task again. Ablation: with the module and `in_use` as on `main` the test fails; restored, it passes.
- **Invalid state/transition and broken invariant**: a live task whose worktree Alondra deletes without checking for unsaved
  work. It breaks "a worktree with unsaved work is not touched without the user's word" (`cancelled_worktrees.rs`):
  the user's word was about another life of the task.
- **Evidence**:
  1. Closing a cancelled task with uncommitted files: `KeptByUser` + a `DiscardWorktrees` card with path P
     (`crates/engine-worktrees/src/cancelled_worktrees.rs`).
  2. `apply_answers` runs at the start of every closer pass (`crates/engine-sdk/src/task_closer.rs::pass`, every 30 s or on every commit) and
     goes over **all** answered, non-withdrawn cards (`crates/engine-worktrees/src/ended_worktrees.rs::covering_cards`, `crates/engine-worktrees/src/cancelled_worktrees.rs`). Nobody withdraws the
     card, and ended tasks' cards were kept (compacted then; whole and on disk since M-LIFE-21).
  3. It does not check whether the task is still cancelled; only `in_use`, which **excludes the task itself**
     (`crates/engine-worktrees/src/task_worktrees.rs::in_use`: `worktree_held_by_other(path, task)` and `other.id != task`).
  4. It deletes with `discard_worktree` = `release(dir, |_| true, give_up=true, ...)` (`crates/system/src/worktree.rs::discard_worktree`):
     no unsaved-work check; it also deletes the branch if it is on a remote or in the default branch.
  5. Reopening a cancelled task is allowed (`reopen_guard`, `crates/domain-model/src/guards.rs::reopen_guard`: terminal + open request; "Reopen" button in
     `crates/daemon-server/src/views/actions.rs::map_action` and the `reopen_task` tool), and the relaunch recreates the worktree in the same folder
     (`reopen(cwd, slug, original...)`, `crates/engine-ports/src/worktrees.rs::reopen`; `RecordTaskWorktree` reopens the record,
     `crates/domain-rules/src/rules.rs::apply`).
- **Minimal sequence**: (1) T works in P with uncommitted files; the user cancels it. (2) Card -> the user picks "Delete".
  (3) `apply_answers` deletes P. (4) Later the user reopens T; the node works in P (recreated) and leaves changes.
  (5) Next closer pass (within 30 s): `apply_answers` deletes P again, with whatever is inside.
  Retry/duplicate: the effect is reapplied on every pass forever; with P absent it only costs git calls.
- **Impact**: loss of the uncommitted work of a live task and of its folder under the node; possible deletion of its local
  branch (if it was on the remote).
- **Deterministic test and ablation**: engine with `Worktrees`/`Disk` doubles (`engine-sdk` closer tests or
  `cancelled_worktrees`): cancelled task with dirty P, answered card `DISCARD`, `apply_answers` -> P deleted; `ReopenTask`,
  the double recreates P with an uncommitted file; `apply_answers` again. Today P disappears. Expected: P stays.
  Ablation: remove the guard.
- **Expected fix and files**: apply the answer once and record it (for example `ReleaseTaskWorktree Removed` of the
  `KeptByUser` record, or mark the card as applied), and only while the task is still cancelled and the record of that
  path is still `KeptByUser`; `in_use` must also count the task itself if it is not finished.
  Files: `crates/engine-worktrees/src/ended_worktrees.rs`, `task_worktrees.rs`.

#### F-GH-3 · The startup sweep of cancelled tasks deletes a worktree that task handed to another, if the other is already closing or the user kept it
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low · **Overlap**: none.
**Status**: FIXED in group G1 (PR #548). The startup sweep filters the launch folder of `task_worktrees` by the end of its record like any other path, and `in_use` counts as owner any other task that holds the path open, also while it is ending (`cancelled_worktrees.rs`, `task_worktrees.rs`). Test: `the_startup_sweep_leaves_the_worktree_a_cancelled_task_handed_to_a_task_still_closing` (`//crates/engine-sdk:engine_sdk_engine_test`); `a_folder_an_open_continuation_launches_in_is_never_swept_even_when_it_looks_empty` now expects the folder to stay while the cancelled continuation still holds it and to go once its close settles it. A card already pending about a folder still covers it whichever task listed it, so two tasks sharing one folder get one card. Ablation: with the sweep and `in_use` as on `main` the worktree is deleted; restored, it stays.
- **Invalid state/transition and broken invariant**: a worktree with record `HandedOver` in T1 (cancelled) and open in T2
  (closing), or `KeptByUser` in T2, deleted by T1's sweep. It breaks "HandedOver: ends with that other task"
  (`crates/core/src/model.rs::Compaction`) and the user's "keep" decision.
- **Evidence**:
  1. `task_worktrees` (task -> launch folder) is never deleted (no `DELETE FROM task_worktrees` exists).
  2. `sweep` chains `stored.get(&task.id)` **without filtering by the end of the record**; it only filters those in
     `task.worktrees` (`crates/engine-worktrees/src/ended_worktrees.rs::sweep`).
  3. `in_use` ignores tasks that are ending: `worktree_held_by_other` and the plans filter `!t.over()`, and `over()`
     includes `ending` (`crates/domain-model/src/checks.rs::worktree_held_by_other`, `crates/domain-model/src/lifecycle.rs::over`).
  4. `settle_path` counts only uncommitted files (`crates/engine-worktrees/src/cancelled_worktrees.rs`), not unpushed commits or ignored files,
     and deletes with `discard_worktree` (`crates/engine-worktrees/src/cancelled_worktrees.rs`).
- **Minimal sequence**: (1) T1 is cancelled; its folder P passes to T2, launched in P (`heir`, record `HandedOver` in T1).
  (2) T2 finishes and its close stops because P has unpushed commits (T2 stays `ending`), or the user picks "Leave" on
  T2's close card. (3) The daemon restarts (every update does that). (4) T1's `sweep`: P exists, is not "in use", nothing
  was asked, 0 uncommitted files -> P deleted.
- **Impact**: the folder disappears under T2's node while it is asked to push its commits (the branch is kept by
  `delete_saved_branch`); ignored files (local configuration, `.env`) and the keep decision are lost.
- **Deterministic test and ablation**: engine with doubles: T1 cancelled with a `task_worktrees` row = P and record
  `HandedOver`; T2 with P open and `ending`; a double with P clean in files but with one local commit;
  `sweep_cancelled_worktrees`. Today P is deleted. Ablation: filter the `stored` path by the end of the record.
- **Expected fix and files**: treat the `task_worktrees` folder as one more record (if the record exists and ended in
  `HandedOver|KeptByUser|UsersOwn`, do not touch it); `in_use` must count as owner the task that has it open even if it
  is ending. Files: `cancelled_worktrees.rs`, `task_worktrees.rs` (`in_use`).

#### F-GH-4 · Closing a task with a merged PR deletes the branch of a remote-less repo (another repo) with commits that exist only there (PR #503)
**Class**: CONFIRMED · **Severity**: S1 · **Probability**: low · **Overlap**: issue #375 (deliver results of repos without a remote) makes this path more frequent; the evidence is new.
**Status**: FIXED on `main` by #532 (commit `ee9bf0dc8`), merged while this phase was being built: the branch goes only when the default branch holds it or, once the task's pull request merged, its tip is on the branch's own copy on a remote, read with `git fetch` then (`branch_is_expendable`, `crates/system/src/worktree.rs`), so a repository without a remote keeps it. Group G1 (PR #548) adopts that fix and adds what it lacked: the `Worktrees` contract case `finished_branches` (repository without a remote), passed by the Mac's git and by the double, and the double now follows the same rule (it still deleted the branch on a merged pull request alone). Engine test: `closing_a_task_whose_pr_merged_in_another_repository_keeps_the_branch_of_its_repository_without_a_remote` (`//crates/engine-sdk:engine_sdk_engine_test`). Ablation: with the double deleting on a merged pull request alone, the contract and the engine test fail; restored, both pass.
- **Invalid state/transition and broken invariant**: commits with no copy anywhere deleted with `git branch -D`. It breaks
  "the branch is deleted when nothing is left to save" (`crates/system/src/worktree.rs::release_finished_worktree`).
- **Evidence**:
  1. `release_all` and the close pass `pr_merged = merged_pr(task).is_some()`: **any** merged PR of the task, in any repo
     (`crates/engine-ports/src/task_worktrees.rs::release_all`, `crates/engine-sdk/src/task_closer.rs::finish_unattended` and `finish_with_worktree`; `crates/domain-rules/src/rules/task_rules.rs::ready_to_start`).
  2. `unsaved` counts 0 unpushed commits if the repo has no remote (`LocalHome::NoRemote`, `crates/system/src/worktree.rs::local_home`,
     `unpushed_commits`): the clean worktree is deleted.
  3. `delete_finished_branch` with `pr_merged=true` skips the "no commits of its own" check and runs
     `git branch -D worktree-<folder>` (`crates/system/src/worktree.rs::delete_finished_branch`).
- **Minimal sequence**: (1) A task works in repo A with a remote (PR merged) and has a worktree in repo B without a remote,
  with commits in `worktree-<t>` not integrated in the local default branch. (2) The task closes. (3) The worktree in B is
  clean -> deleted -> `git branch -D` -> B's commits are left without a reference.
- **Impact**: loss of committed work in the local repo (recoverable only by hand with `git fsck` before a gc).
- **Deterministic test and ablation**: without real git, at the rule level: extract in `crates/system` the "delete branch"
  decision into a pure function over the facts (`remote exists`, `branch contained in the default branch`, `merged PR of
  THIS branch`) and test it; plus a case in the `Worktrees` contract (`engine-doubles/src/contract.rs`) with the double
  modelling a "repo without a remote". Today the double deletes the branch on `pr_merged` alone
  (`crates/engine-doubles/src/worktrees.rs::release_finished_worktree`), like the adapter.
- **Expected fix and files**: `pr_merged` must mean "the PR whose head is this branch is merged" (same repo and
  `head_ref`), and a branch with commits that are neither on a remote nor in the default branch is never deleted. Files:
  `crates/system/src/worktree.rs`, callers in `task_worktrees.rs` and `task_closer.rs`.

#### F-GH-5 · Post-merge work declared and the node idle: the task stays "Working" forever, its host is never released and it holds a slot
**Status: FIXED** in #553. On `main` an idle rest after the merge woke the node and then opened a case for the
orchestrator, but nothing ended the work: the documented rule (a turn after the merge that ends with nothing running ends
the work unless the node declared it again) was lost with the `claude --bg` node machine in #173, which left
`PostMergeWork.turn_since` never set and `PostMergeEnd::TurnEnded` never recorded. Now `record_runtime_facts` marks
`turn_since` when a turn starts (`TurnStarted`, `TurnUnprompted`) and a declaration resets it; `finish_observed_turn` ends
the work with `PostMergeEnd::TurnEnded` when the turn ended empty, `turn_since` is set, the PR merged
(`work_after_merge`), the activity is `Resting` (no own work), no input waits, no card holds it and the work waits for no
task. Tests: `answered_card_tests::after_the_merge_a_turn_that_ends_idle_without_declaring_its_work_again_ends_that_work`
(without the fix the work stays owed) and `…_a_turn_that_ends_behind_work_of_its_own_leaves_that_work_owed`.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium-low · **Overlap**: the stalled-node recovery work (phases 2-3: contradictions without a timer, `WakeUntaken`) and the node anomaly detection work (signal "turn that ends with no delivery or own work"). Neither names the post-merge case; the evidence is new for them.
- **Invalid state/transition and broken invariant**: a `PostMerge` obligation with nothing that will end it. It breaks "only a
  finished or cancelled state owes nothing; every step has an owner that gives it" (`docs/architecture/task-states.md`,
  "Who owes the next step") and the product rule that a task only waits for capacity or for the user.
- **Evidence**:
  1. Only a fact ends post-merge work (domain-model `crates/domain-model/src/lifecycle.rs::record_runtime_facts`; `crates/engine-sdk/src/task_closer.rs`).
  2. The node's turn ends idle and there is no deadline for this in `obligation_policy` (only HandInput, Wake, Answer; since #516 only HandInput and Wake, `crates/domain-model/src/obligation_policy.rs::deadline` at `68770a298`: the step still holds).
  3. `can_release_host` is false while post-merge is owed (`crates/domain/src/lifecycle.rs::can_release_host`): `idle_release` does not close
     the host, so the "host end -> resumed session or card" (`crates/domain/src/lifecycle/observations.rs::runtime_fact`) never arrives either.
  4. The closer only restarts its row (`hold_while_working_after_merge`, `crates/engine-sdk/src/task_closer.rs::hold_while_working_after_merge`), without a message.
  5. The obligation shown belongs to Alondra (`Finishing -> (Alondra, Close)`, `crates/domain/src/lifecycle/obligation.rs::owes`) or Working(AfterMerge)
     (`crates/domain/src/lifecycle.rs::live`); `holds_slot` counts `PostMerge` (`holds_slot`).
- **Minimal sequence**: (1) The node declares `post_merge_work{reason}` and delivers. (2) The user accepts, Alondra merges,
  `post_merge_reminder` reaches the node (once, `crates/domain-rules/src/rules/close_rules.rs::wrap_up_step`). (3) The node launches something, ends its turn
  without `post_merge_work` without a reason, and leaves no background work (or leaves it and when it ends the Wake opens
  a turn that again ends without closing). (4) Nothing else happens: task "Working", host alive, slot held.
- **Impact**: a stuck task that the user can only free if they notice and write to the node; host memory and a gate slot
  lost indefinitely.
- **Deterministic test and ablation**: pure domain or `crates/machine-model`: declare post-merge, merge, end the turn with
  the session idle and no work; run the virtual clock: today the model detects nothing (the session "is alive"). Check
  `host_releasable == false` and an obligation with no pending fact. Ablation: n/a (it is the absence of a rule).
- **Expected fix and files**: without a timer (product decision), treat "turn ended idle with `PostMerge` owed, no own work
  and no pending input" as a lifecycle contradiction: give the turn back to the node with the reminder (like `Wake`) and,
  if it happens again, raise a `PostMergeProblem` card to the user. Files: `crates/domain` (end-of-turn observations),
  `domain-model/src/lifecycle.rs`.

#### F-GH-6 · An attachment of a user message to an open task is deleted after 30 days even though the task is still open
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low · **Overlap**: STORE (M-STORE-13) does not cover the files folder; new.
**Status**: FIXED in group G1 (PR #548), with the user's decision on `files/`. Retention indexes the lifecycle journal and pending inputs of open tasks and the bodies of open requests, so a message's upload stays while its task is open; only Alondra's own folders (`tasks`, `results`, `uploads`, `images`, `domain-v2`, `documents`) are ever deleted from, and anything else is listed and never removed (`crates/engine-ports/src/files_retention.rs`). Tests: `an_upload_a_message_of_an_open_task_names_stays_after_thirty_days`, `a_file_outside_alondras_folders_is_listed_and_never_deleted`. Ablation: both fail with the old rules; restored, both pass.
- **Invalid state/transition and broken invariant**: `files/uploads/<id>` deleted while a live entry of the task names it.
- **Evidence**:
  1. The message carries the absolute path of the attachment in its text (`crates/daemon-engine/src/domain_messages.rs::wording`,
     `uploads::delivery_note`) and is stored as a lifecycle entry, not as a card.
  2. `References::of` scans only `interactions` and `document_revisions` (`crates/engine-ports/src/files_retention.rs::References`).
  3. No reference -> "without owner" -> 30 days from its mtime (`stored`, `keep_for`).
  4. Since #503 the hourly pass deletes it (`crates/engine-kernel/src/retention.rs::run`).
- **Minimal sequence**: (1) The user sends a task a message with an image. (2) The task stays open (paused, waiting on
  dependencies, scheduled) for more than 30 days, or the message waits for a paused node. (3) The hourly pass deletes the
  image; the node, on reading it or after a session handover, does not find it.
- **Deterministic test and ablation**: `files_retention` tests, no git: a state with an open task whose journal has a `Told`
  with `files/uploads/u-1/x.png` and the file with an mtime 31 days old; `sweep` today marks it `remove`. Ablation: also
  index entries of open tasks and request bodies.
- **Expected fix and files**: `References::of` must include texts of entries of non-finished tasks, bodies of open
  requests and scheduled launches. File: `crates/engine-ports/src/files_retention.rs`.

#### F-GH-7 · A merge that GitHub blocks for a required review goes back to the node and invalidates the user's acceptance, in a loop
**Status**: FIXED in G7 (PR #606). `Status` carries `review_required` (GitHub's `reviewDecision` is
`REVIEW_REQUIRED`, read in the same `gh pr view`, `github-gh/src/merges.rs`). The merger checks it before claiming
and merging when the PR is not `CLEAN`, and again in `merge_failed`: it raises one «Get PR #n approved on GitHub»
card and waits, with the acceptance valid and nothing handed back; the card is withdrawn once the review is in
(`domain_merges.rs`, `ask_review`/`clear_review`). `CHANGES_REQUESTED` still goes back to the node as before. Test:
`domain_merges::tests::a_merge_github_holds_for_a_required_review_waits_for_it_with_the_acceptance_intact`.
Ablation in the PR.
Merge-button task: on top of that, GitHub's verdict on merging (`MergeVerdict`, read through `gh` and recorded by `ObserveMergeVerdict`) tells the delivery card why the merge waits: the card carries the merge button disabled, with that reason under it, on iPhone, Mac and the terminal (`CardAction::offered` keeps a disabled action only when it says why; `views/src/card.rs` `blocked_merge`), and it turns usable on its own when GitHub allows the merge. Tests: `a_merge_github_refuses_for_a_required_review_waits_and_keeps_the_acceptance`, `a_merge_github_does_not_allow_yet_shows_the_merge_disabled_and_says_why_on_every_client`, the goldens `card-merge-blocked*.json`, the Swift snapshots `test_aMergeGitHubDoesNotAllowYetIsDisabledAndSaysWhy` and scenario `merge-waits-for-the-review-github-requires`.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium in repos with a mandatory review, none without one · **Overlap**: none.
- **Invalid state/transition and broken invariant**: the node receives "fix and deliver again" for something only a person can
  give on GitHub, and the user's acceptance is invalidated. It breaks the distinction the merger itself makes for checks
  that ask for action ("card and wait", `crates/engine-github/src/domain_merges.rs::step`).
- **Evidence**:
  1. `gh pr merge` fails ("A review is required").
  2. `merge_failed` (`crates/engine-github/src/domain_merges.rs::merge_failed`): state Open, same head, not queued; `merge_state == Other` (BLOCKED) with
     all required checks passed -> continues; `can_merge` = true (write permission) -> not `timed_out` and not `Clean` ->
     `failed` -> `hand_back` with `Instruction::Conflicts` (`failed`, `record_merged`) -> `invalidate_feedback`
     (`crates/domain-rules/src/rules.rs::apply`, `invalidate_feedback`).
  3. The test `blocked_without_required_checks_is_left_to_githubs_answer` (`crates/engine-github/src/domain_merges/tests.rs::blocked_without_required_checks_is_left_to_githubs_answer`) only checks
     that the merge is attempted.
- **Minimal sequence**: a repo with a mandatory review; the user accepts; Alondra tries the merge; GitHub rejects it; the
  node receives the rejection and delivers the same head again; the user accepts again; this repeats until someone
  approves on GitHub.
- **Impact**: duplicated work by the node and the user; a new delivery card on every round.
- **Deterministic test and ablation**: engine with `FakeGithub`: `open_blocked(7, HEAD, Checks::None)` and `merges[7] =
  Err("...review is required")`; accept; `merge_due`. Today: feedback to the node and invalid acceptance. Expected: a
  "needs a review on GitHub" card and waiting, acceptance intact. Ablation: remove the new branch in `merge_failed`.
- **Expected fix and files**: read `reviewDecision` (or the reason for BLOCKED) in `Status`; with a pending review, wait and
  tell the user as with `ActionRequired`, without `hand_back`. Files: `crates/github-gh/src/merges.rs`,
  `crates/engine-ports/src/github.rs` (`Status`), `crates/engine-github/src/domain_merges.rs`.

#### F-GH-8 · The GitHub API limit still raises technical cards: one per PR in the watcher and another per PR in the merger
**Status**: FIXED in G7 (PR #606). `GhFailure::RateLimited` is GitHub's spent limit, told by typed signals
only, never by `gh`'s words: an `HttpAnswer` that `rate_limited()` (429, or 403 with no requests left or a
`retry-after`), or a GraphQL answer with an error of type `RATE_LIMITED` (`graphql_rate_limited`). `gh pr view`
only prints text, so a failed read of the watcher or of the merger asks the same address through
`gh api graphql --include` once, the call the watcher already made to tell a missing PR (`view_failure`,
`limit_failure`, `github-gh/src/cli.rs`, `merges.rs`). It counts toward no card: the watcher logs it and reads again next
round (reads and closes); the merger's `troubled` ignores it, and a merge, a `ready` or a read after a failed merge
that hit it waits for the next poll instead of a retry that ends in a hand-back. Showing «waiting for the GitHub
API» on the task is not part of this fix. Tests: `domain_github::tests::githubs_api_limit_never_raises_a_card_in_the_watcher`,
`domain_merges::tests::githubs_api_limit_never_raises_a_merge_card_or_hands_the_delivery_back`, and the
classification in `github-gh` `cli_tests::githubs_rate_limit_is_told_apart_from_other_failures`. Ablation in the PR.
**Class**: CONFIRMED (behavior; what exactly the earlier change that stopped GitHub rate-limit cards intended is not in this history) · **Severity**: S2 · **Probability**: low (only with the limit exhausted for more than 5 min) · **Overlap**: the earlier change that stopped GitHub rate-limit cards (done) did not reach these two paths; the evidence is new.
- **Invalid state/transition and broken invariant**: a card to the user for a wait that resolves itself (product rules "no
  technical cards" and "cards only when actionable"). The only code that recognizes the limit is `HttpAnswer::rate_limited`
  in the read of required checks (`crates/github-gh/src/merges.rs::rules_read`) and in the reports (`crates/cli-report/src/report/github.rs::classify`):
  that is the visible effect of the finished task.
- **Evidence**:
  1. The observer returns `gh`'s stderr as an unclassified `String` (`crates/github-gh/src/cli.rs::observe`).
  2. `ObservationFailures::failed` raises «Alondra no puede leer el PR» ("Alondra cannot read the PR") after 5 consecutive
     failures, per PR (`crates/engine-github/src/domain_github.rs::close_failed`).
  3. In the merger, `GhFailure` has no limit case (`crates/engine-ports/src/github.rs::GhFailure`) and `raise_trouble` raises "Alondra
     can't merge PR... check gh auth status" after 15 min of failures (`crates/engine-github/src/domain_merges.rs::raise_trouble`).
- **Minimal sequence**: with 20 watched PRs and the GraphQL budget exhausted, every `gh pr view` fails for the hour; after
  5 minutes there are 20 cards «no puedo leer el PR #n» ("I cannot read PR #n"); an accepted PR adds another at 15 min.
- **Deterministic test and ablation**: domain with `FakeObserver`/`FakeGithub`: "API rate limit exceeded" failures 5 times
  -> today there is a card. Expected: none; the task shows "waiting for the GitHub API" (`Room(capacity)`). Ablation:
  remove the classification.
- **Expected fix and files**: classify the limit in `github-gh` (`gh` text / HTTP 429/403 with `x-ratelimit-remaining: 0`)
  as a transient failure with a reset time; do not count it toward cards; space the reads until the reset.

#### F-GH-9 · The merger rereads GitHub on every domain commit for a PR closed outside or with a new head, until the watcher sees it
**Status**: FIXED in G7 (PR #606). `step` records what it read (`observe_status`) when GitHub reports the PR
closed or open at another head, as it already did for a merge, so the PR stops being due at once. Test:
`domain_merges::tests::a_pr_closed_or_pushed_outside_alondra_is_recorded_and_read_once` (10 merger passes, one
GitHub read, for both cases). Ablation in the PR.
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: medium · **Overlap**: none stated; it brings the call volume close to the F-GH-8 limit.
- **Evidence**:
  1. `step` returns `Settled` without recording anything when GitHub says Closed or Open with another head
     (`crates/engine-github/src/domain_merges.rs::step`).
  2. `Settled` clears `waited` (`merge_due`), so the PR is still "due" (the domain has it Open with the old head, `due`,
     `due`).
  3. The loop, which wakes on every commit (`hand_back`), calls `gh pr view` again without waiting for `poll`. This lasts
     until the watcher's next round (at most 60 s), with dozens of commits per second when nodes are active.
- **Impact**: bursts of calls to GitHub that approach the limit of F-GH-8.
- **Deterministic test and ablation**: `FakeGithub.reads`: accepted PR; GitHub says it is Closed; 10 unrelated domain commits
  -> today `reads` grows by 10. Expected: 1. Ablation: record the observation or keep `waited`.
- **Expected fix and files**: record what was read (`observe_status`) in those two cases, as it already does for Merged.

#### F-GH-10 · A «delete» answer about a launch folder the domain never recorded is applied again on every closer pass
**Class**: CONFIRMED · **Severity**: S1 · **Probability**: low · **Overlap**: F-GH-2 (same card, the path without a record).
**Status**: FIXED (review of PR #548). After deleting, `apply_answers` records the path `Removed` whether or not the task had a record of it: `ReleaseTaskWorktree { end: Removed }` on an ended task now inserts a `Removed` record (`origin: Task`) for a path it never recorded, and any other end is still `not_found` (`crates/domain-model/src/rules.rs`, `crates/engine-worktrees/src/ended_worktrees.rs`). Tests: `a_delete_answer_about_a_folder_the_domain_never_recorded_is_applied_once` (`//crates/engine-sdk:engine_sdk_engine_test`), `an_ended_task_records_as_removed_a_launch_folder_it_never_recorded` (`//crates/domain-model:domain_model_test`). Ablation: with `apply_answers` releasing only recorded paths (as on `main`), the folder made there after the answer is deleted again and the engine test fails; restored, it passes.
- **Evidence**: the folder the sweep or a cancellation lists can be only the task's launch folder (`task_worktrees`), with
  no record in `task.worktrees`. `apply_answers` lets `recorded == None` through and, after `discard_worktree`, recorded the
  end only `if recorded.is_some()` (`cancelled_worktrees.rs`, on `main` at `8d46b4783`). Nothing marks the answer applied,
  so every closer pass (every 30 s or on every commit) deletes whatever is at that path again.
- **Minimal sequence**: cancelled task with an unrecorded launch folder P holding a file; the startup card; «Delete»; P
  deleted; a worktree is made again at P with a new file; next closer pass: P deleted again.
- **Deterministic test**: engine with the `Worktrees` double; `make_worktree` recreates P; three closer passes and a sweep.

#### F-GH-11 · The startup sweep deletes a folder another finished task kept with «Leave», and commits not pushed
**Class**: CONFIRMED · **Severity**: S1 · **Probability**: low · **Overlap**: F-GH-3 (that fix read only the cancelled task's own record).
**Status**: FIXED (review of PR #548). `sweep` skips a path that any task's record ended `KeptByUser` or `UsersOwn`, a path whose own record ended at all, and a path whose worktree holds commits no remote has (`settle_path` with `keep_unpushed`, through `Worktrees::unsaved`); such a folder is left as it is, with no card (`crates/engine-worktrees/src/ended_worktrees.rs`). The cancellation itself (`release_cancelled`) is unchanged. Tests: `the_startup_sweep_never_deletes_a_folder_a_finished_task_kept_with_commits_not_pushed`, `the_startup_sweep_leaves_a_cancelled_worktree_whose_commits_no_remote_has` (`//crates/engine-sdk:engine_sdk_engine_test`). Ablation: with the sweep as on `main` both fail (the folder is deleted); restored, both pass. Since the component `task-close`, `settle_path` and those two tests are gone: a worktree with commits no remote has goes to the discard card, and a path some record keeps for the user is never swept (`kept_by_user`).
- **Evidence**: `release_cancelled` hands an unrecorded launch folder to the task working in it (`heir`) but records the end
  only for recorded paths, so the cancelled task T1 keeps a `task_worktrees` row P with no record. T2 then finishes, its
  close stops on commits not pushed and the user answers «Leave it open»: T2's record of P ends `KeptByUser`. At the next
  daemon start, T1's `sweep` filtered P only by T1's records (none), `in_use` ignores ended records, no discard card asked
  about P, and `settle_path` counts only uncommitted files (0), so P was deleted.
- **Impact**: the folder the user said to leave disappears with its ignored files; commits on a detached head or another
  branch are left unreachable.
- **Deterministic test**: engine with the `Worktrees` double: T1 cancelled with launch folder P, T2 recorded in P,
  `local_commit(P)`, three failed closes, «Leave», then `sweep`.

### Hypotheses

#### H-GH-1 · An old observation applied late invalidates an acceptance
`ObservePrState` carries no version; any different head invalidates (`crates/domain-rules/src/rules.rs::apply`). `apply` compares with the round's
snapshot (`crates/engine-github/src/domain_github.rs::apply`), so it needs the snapshot to be older than the read and the read older than the domain
(two pushes within one watcher round, or the merger/`catch_up_task` writing in between). Missing: measure whether it happens
with auto-merge. Overlap: the stable pull request identity work ("repeated or out-of-order observations").

#### H-GH-2 · Moving an already-merged PR resurrects it as Open
`RegisterPr` from another task on a PR of a terminal task writes `state: Open, merged_head: None` without looking at the state
(`crates/domain-rules/src/rules.rs::apply`); the next observation turns it back into Merged as "just merged" (`crates/domain-rules/src/rules.rs::apply`, a notice and a
possible `merged_delivery` of the new task). Missing: check whether any real flow registers a merged PR. Overlap:
the stable pull request identity work.

#### H-GH-3 · PR images deleted while the cache thinks they are fetched
`pr_images::keep` stores into `files/images` (`crates/engine-ports/src/pr_images.rs::keep`); no card names them, so after 30 days from their mtime
they are "without owner"; the in-memory cache (`crates/daemon-server/src/client_routes/pr_details.rs::bring_for`) keeps returning them until restart. Missing: see
whether `markdown::keep` rewrites the file (and renews the mtime) when it already exists.

#### H-GH-4 · Restart with a PR in the merge queue
`queued` is lost; if the user authorized and checks are missing that the account can skip, `step` would call
`gh pr merge --admin` on a queued PR (`crates/engine-github/src/domain_merges.rs::step`, `step`). Missing: what GitHub does with `--admin` on a PR
in the queue.

#### H-GH-5 · The scratch of a reopened task no longer exists
`finish` deletes `files/tasks/<id>` on close (`crates/engine-sdk/src/task_closer.rs::finish`); a new session that took over the conversation reads
`conversation-<session>.md` from there (`crates/engine-sdk/src/sdk_owner/session_refresh.rs::write_conversation`). After a reopen, the resumed session may ask for a deleted
file. S3. Missing: confirm that a reopened task's new session still looks for that file.

#### H-GH-6 · A branch PR noted for a task and registered meanwhile by another live task blocks that task's final delivery for good
Added at `68770a298` while re-checking #537 (the mechanism predates it; #537 made the branch read the only way a PR is
noted). Owner: the stable pull request identity work (referred table); no fix group here.
What is claimed: task A presents a final delivery; `catch_up_task` reads GitHub's open PR P of one of A's worktree
branches and, since nobody registered P, notes it (`NotePrOpened`, `crates/engine-github/src/domain_github.rs::catch_up_task_using`;
`crates/domain-rules/src/rules.rs::apply`). If task B registers P before A's note is read, every later
`RecordOpenedPr { A, P }` is refused with `pr_owned_by_other_task` (`crates/domain-rules/src/rules.rs::apply`); the refusal rolls back the
removal of the note, so A keeps P in `opened_prs`. `read_opened` retries it every watcher round and only logs
(`crates/engine-github/src/domain_github.rs::read_opened`), and A's every presentation is refused with `pr_being_read` ("send the same result again in
a moment", `crates/domain-rules/src/rules.rs::apply`). A's node cannot clear it either: its `register_pr` of P is refused the same way while
B is live (`apply`), and `RecordOpenedPr` has no terminal-owner branch, so the note outlives B too unless A's node
registers P after B ended (which moves it). Severity if confirmed: S2 (A cannot deliver; cancelling is the way out).
Missing to confirm: a real flow in which two live tasks work on the same branch, so that B registers the PR of A's
worktree branch between A's note and its read (a handed-over worktree leaves A's open worktrees, `open_worktrees`).
Proposed test: pure domain, two tasks, `NotePrOpened{A,P}`, `RegisterPr{B,P}`, `RecordOpenedPr{A,P}` refused, then A's
`PresentResult{is_final}` refused with `pr_being_read`; expected: the note dropped when another live task owns the PR.

## Orchestrator and schedules (`ORCH`)

Scope: `crates/engine-orchestrator` (executor, recovery, watchdog, inbox, providers),
`crates/daemon-engine/src/domain_orchestrator_tools.rs`, `crates/core/src/orchestrator.rs`, `orchestrator.json`,
the `cancel|acknowledge|retry` subcommands of the orchestrator CLI, the `Answer` deadline
(`daemon-engine/src/obligation_watch.rs` + `orchestrator_inbox::overdue`), and schedules
(`domain-model/src/schedule.rs`, `engine-sdk/src/domain_schedule_runner.rs`, `domain_schedule_api.rs`, tables
`schedules`, `schedule_runs`, `schedule_failed_launches`, `auto_launches`, `schedule_paid_accounts`). Audited at commit
`1567967b9`, by reading only. Re-checked for #516 at `68770a298`: the `Answer` deadline and `orchestrator_inbox::overdue`
no longer exist (M-ORCH-5, M-ORCH-6); `orchestrator_inbox.rs` was read whole at that commit.

### M-ORCH-1 · Orchestrator execution (`orchestrator.json`, `Runtime`)

```toml state-machine
id = "M-ORCH-1"
code = ["crates/engine-orchestrator/src/domain_orchestrator.rs::Runtime", "crates/engine-orchestrator/src/domain_orchestrator.rs::Failure", "crates/engine-orchestrator/src/domain_orchestrator.rs::Run", "crates/engine-orchestrator/src/domain_orchestrator.rs::handled", "crates/core/src/model.rs::OrchestratorState"]
truth = ["file:orchestrator.json", "sqlite:orchestrator_session", "sqlite:orchestrator_hold"]
```

- **Kind**: implicit, composite. **Defined in**: `crates/engine-orchestrator/src/domain_orchestrator.rs::Runtime` (`Runtime`), `Failure` (`Failure`),
  `Run` (`Run`).
- **Source of truth**: the file `HOME/orchestrator.json` (written as `.next` + rename), one writer at a time under
  `Orchestrator.record` since G3 (F-ORCH-7). **Copies and derivatives**: `DomainRuntime.orchestrator_rests` (atomic, reloaded on every tick `prompt`),
  `Orchestrator.runs/stop/host` in memory (`crates/engine-sdk/src/engine.rs::engine`), rows `orchestrator_batch_runs`/`delivery_attempts`
  (M-ORCH-2/3). `status()` derives the phase (`crates/engine-sdk/src/engine.rs`). The row `orchestrator_hold` keeps since when batches have
  failed: while it is there the waiting messages age from that moment, and a handled batch deletes it. The file and the database are written in different
  transactions, so they can diverge; `recovery.rs` exists to reconcile them.
- **States** (a combination of fields):

| State | active_run | last_error | failure | Notes |
|---|---|---|---|---|
| Idle | None | None | None | `status` = idle |
| Waiting | None | Some | Launch | A batch failed (`consecutive_failures` > 0): the next one needs an event (`count_failure`) |
| Stopped | None | Some | Launch | 5 or more failures in a row: its unsplit requests say so and offer «Try again»; waiting messages do not expire; no card |
| Running | Some(spawned=false/true) | None | None | `cancel_requested` may be true |
| Ambiguous | Some | Some | Interrupted/Denied/Cancelled | card `problem-orchestrator-<run>`; `status.can_retry` |
| Limited | -> Idle | None | None | with `batch_handoffs` if there were effects `downtime_or_denial_never_commits_or_changes_approvals` |
| Failed with no exit | None | Some | Launch | see F-ORCH-3; `status` = failed, no actions |

- **Events**: tick (claim -> execute -> `BatchEnd`), `handled`, `failed`, `cancel/acknowledge/retry` (HTTP and the answer to
  the card through `apply_problem_answers` `crates/cli/src/service_setup/recovery.rs`), `recover`/`startup_recovery`/`repair_incomplete`, watchdog.
- **Allowed transitions** (essential):
  - Idle -> claim [selection ok, no pause, pending messages or resolutions] -> Running (`a_tool_call_the_domain_refused_does_not_stop_a_batch_that_finishes`).
    The selection prefers the account of `conversation`: while that account is signed out it refuses with
    `account_signed_out`, the orchestrator stays Idle waiting (`account_wait`) and no batch starts on another
    account; the account check or a Claude answer that signs it in again ends the wait on the next tick
    (`the_orchestrator_waits_for_the_sign_in_of_its_conversation_account_while_another_has_a_session`).
  - Running -> `Handled` -> Idle (`handled` `external_changes_and_symlinks_fail_closed`: `finish_batch`, `settle_orchestrator_batch(Handed)`,
    `announce_request_tasks`, `rested`, `hand_replans`, `settle`).
  - Running -> `NotStarted`/no effects -> Waiting (`count_failure`). A quota limit does not count.
  - Running -> storage failure or watchdog restart before the end was recorded -> `repair_incomplete` -> Waiting,
    counted the same way. A count the failing disk cannot write is kept in memory (`Orchestrator.unwritten`).
  - Waiting/Stopped -> one more batch on an event: a message newer than the last launch saw, another account or model,
    an account that gets its session back, a daemon restart, or «Try again». No clock starts one. One exception needs
    no event: the provider lost the conversation, so the next batch starts a new one (below 5 failures).
  - Running -> `Denied` with no Alondra call, no admitted operation and no turn that acted (`refused_before_any_work`) -> the
    same Waiting as `NotStarted`, no card; a Codex account that refused its native policy becomes `PolicyRefused`
    (`RecordAccountPolicyRefused`), a state apart from exhausted that no time clears, so selection skips it. `resume_stopped` treats a remembered `Denied` with no calls the same way.
  - Running -> `Interrupted`/`Denied`/`Cancelled{effects}` with doubtful effects -> Ambiguous + card (`crates/cli/src/service_setup/recovery.rs`).
  - Running -> `Interrupted` with confirmed effects -> handoff + Backoff (`external_changes_and_symlinks_fail_closed`).
  - Running -> `Limited` -> Idle (+handoff).
  - Ambiguous -> acknowledge -> Idle with `pending_resolutions` (`interactive_with`); -> retry -> Idle, messages `retryable`
    (`interactive_with`).
  - Daemon start: `startup_recovery` -> `repair_incomplete` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`); see F-ORCH-1.
  - Since #516 (at `68770a298`, `handled` `crates/engine-orchestrator/src/domain_orchestrator.rs::handled`): after `finish_batch`,
    `settle_orchestrator_batch(Handed)`, the announcements and `rested`, it reads whether a message already waits
    (`tick_with_clock`) **before** adding its own notices (`hand_replans`, `tick_with_clock`; `go_on_after_the_task_limit`, `tick_with_clock`,
    M-ORCH-13), and settles the inbox (`tick_with_clock`) only when nothing waited. An idle `tick` settles too, but only with no
    pending message or resolution, no usage pause, a selectable account and `last_error` None (`tick`).
- **Rejected**: `acknowledge/retry` of another run -> `bail!` -> HTTP 409 (`decide`); `decide` requires `last_error`
  except for `Cancel`.
- **Terminals**: none; it is a cycle.
- **Invariants**: assumed, not enforced: `failure.is_some() => last_error.is_some()`; Ambiguous => an open card.
  Representable but meaningless: `active_run=None AND failure=Denied`.
- **Persistence and restart**: the file survives; `runs`, `stop`, `host`, the watchdog and the deadline clock are lost.
  An empty `runs` after a restart is exactly what makes a batch "cold" (F-ORCH-1).
- **Concurrency**: one loop (`run`) with `Ownership` (a file lock between processes) and `HostGuard` (one host). The
  HTTP server's `cancel` and the closure `mark_spawned` read, change and write under `Orchestrator.record`, and every
  other write takes the same lock (F-ORCH-7, fixed). The tick's own copy is still held across a batch; it is the
  only writer while the batch runs besides those two.

### M-ORCH-2 · Delivery of each message to the orchestrator (outbox)

```toml state-machine
id = "M-ORCH-2"
code = ["crates/store-sqlite/src/lib.rs::finish_message", "crates/store-sqlite/src/batch_recovery.rs::settle_orchestrator_batch", "crates/engine-ports/src/journal.rs::resolve_uncertain", "crates/core/src/delivery.rs::State"]
truth = ["sqlite:domain_outbox", "sqlite:delivery_attempts", "sqlite:orchestrator_deliveries"]
```

- **Kind**: explicit in SQL (chains with a version CAS). **Defined in**: `crates/store-sqlite/src/lib.rs::claim_selected_orchestrator_batch`, `resolve_uncertain_authenticated`;
  `crates/store-sqlite/src/batch_recovery.rs::settle_orchestrator_batch`.
- **Source of truth**: `domain_outbox.state` + `delivery_attempts(state,version,reason)` +
  `orchestrator_deliveries(attempt,session)`.
- **States**: pending -> dispatching (claim) -> handed | retryable | uncertain | discarded; uncertain -> retryable |
  discarded (`resolve_uncertain`, reason `explicit_user_reconciliation`). `discard_expired_orchestrator_messages` moves
  pending/retryable to discarded after 24 h (`crates/store-sqlite/src/lib.rs::discard_expired_orchestrator_messages`, TTL in `crates/engine-ports/src/journal.rs::ORCHESTRATOR_MESSAGE_TTL_MS`).
- **Guards**: `finish_message` only from `dispatching` with the expected version (`crates/store-sqlite/src/lib.rs::finish_message`);
  `settle_orchestrator_batch` does not overwrite a newer attempt of the same message (`crates/store-sqlite/src/batch_recovery.rs::settle_orchestrator_batch`).
- **Terminals**: handed and discarded; retryable goes back to pending for the purposes of `pending_messages`.

### M-ORCH-3 · Batch (run) in the database

```toml state-machine
id = "M-ORCH-3"
code = ["crates/store-sqlite/src/batch_effects.rs", "crates/store-sqlite/src/batch_recovery.rs::unfinished_orchestrator_batches"]
truth = ["sqlite:orchestrator_batch_runs", "sqlite:orchestrator_batch_decisions", "sqlite:orchestrator_tool_operations", "sqlite:orchestrator_batch_effects", "sqlite:orchestrator_batch_reports", "sqlite:orchestrator_batch"]
```

- **Kind**: implicit, composite. **Defined in**: `crates/store-sqlite/src/batch_effects.rs::SCHEMA` (schema).
- **Source of truth**: `orchestrator_batch_runs(run, session, data_epoch, selection, ended)`,
  `orchestrator_batch_decisions(target)`, `orchestrator_tool_operations(state started|succeeded|uncertain)`,
  `orchestrator_batch_effects(pinned)`, `orchestrator_batch_reports`.
- **States**: open (`ended=0`) -> with a user decision -> finished (`finish_batch` `finish_batch`). Operations: started ->
  succeeded | uncertain.
- **Cross-cutting use**: `user_notices_in_open_passes` (`crates/store-sqlite/src/lib.rs::user_notices_in_open_passes`) holds the user notices of cards created in a
  batch with `ended=0` (rule 10).
- **Persistence and restart**: everything survives; `unfinished_orchestrator_batches` (`crates/store-sqlite/src/batch_recovery.rs::unfinished_orchestrator_batches`) is the
  entry point of recovery.

### M-ORCH-4 · In-memory state of the executor

```toml state-machine
id = "M-ORCH-4"
code = ["crates/engine-orchestrator/src/engine.rs::Orchestrator", "crates/engine-orchestrator/src/domain_orchestrator.rs::Run"]
truth = ["memory"]
```

- **Kind**: implicit. `Orchestrator { host, stop, runs, unwritten }` (`crates/engine-sdk/src/engine.rs::engine`), `Watchdog { progress, since, fired,
  restart_pending }` (`crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs::Watchdog`), `DomainRuntime.orchestrator_progress`
  (`crates/engine-kernel/src/domain_runtime.rs::note_orchestrator_progress`), `orchestrator_rests`. All of it is lost on restart. The watchdog fires
  after 5 min without progress while requests without a task exist (`crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs::observe`, `waiting_requests`) and restarts the
  executor (`supervised_tick_at`).

### M-ORCH-5 · Settling the inbox (`orchestrator_inbox::steps/settle`)

```toml state-machine
id = "M-ORCH-5"
code = ["crates/engine-orchestrator/src/orchestrator_inbox.rs"]
truth = ["derived"]
```

- **Kind**: implicit (numbered letters keyed by id). **Defined in**: `crates/engine-orchestrator/src/orchestrator_inbox.rs::steps`, `unsplit`, `unsettled`.
- **Events and transitions, per request without a task**: message -> `Close`; request -> `UnsplitNotice-1` (to the
  orchestrator) -> `UnsplitProblem-n` (to the user) -> answer `close` -> `Close(withdrawn)`; `retry` -> a new round.
  Suggestion -> `UnsettledNotice` once.
- **Guard**: only when nothing is pending for the orchestrator and (in `tick`) `last_error` is None
  (`crates/engine-orchestrator/src/domain_orchestrator.rs::tick_with_clock`).
- **Persistence and restart**: idempotent: the letter id is derived; `carry_out` refuses to create an existing letter
  (`tick_with_stop`).
- **Since #516** (at `68770a298`; `orchestrator_inbox.rs` whole, 1-512 without tests): one rule settles everything the
  orchestrator owes, read from state, with no clock (module doc `crates/engine-orchestrator/src/orchestrator_inbox.rs`).
  - **Items** (`steps` `steps`, `owed` `owed`): per open request without a task and without an orchestrator question
    to the user about it (`asked_about`, `asked_about`): a message closes (`Step::Close`), a user's request goes
    `UnsplitNotice-n` → `UnsplitProblem-n` (`unsplit`, `unsplit`); per live task: a node's suggestion
    (`unsettled`, `unsettled`), a stopped node's case (`stalled`, `stalled`), a node's question (`unanswered`,
    `unanswered`) and a held plan review not asked about (`unreviewed`, `unreviewed`); and the retired problems of older
    releases are withdrawn (`steps`, `retired_problem`).
  - **States per item**: no reminder → reminder `n` sent (an inbox card to the orchestrator, id `<prefix><subject>-<n>`,
    `inbox_card` `inbox_card`) → reminder read (`reminded`, `reminded`: a card whose id has the numbered form and whose
    message is `handed` in the outbox, `orchestrator_notice_read`, `crates/store-sqlite/src/lib.rs::orchestrator_notice_read`) → Alondra's
    outcome: `Raise` of the user's problem for a request, `Discard` of a suggestion, `SettleStall(Instruct |
    Unsettled)` of a case (`Instruct` while the task has attempts left and is not delivered), `Withdraw` of a question,
    `ReleaseUnreviewed` (`SettlePlanReview(Unchanged)`) for each held task. A reminder never read (its message
    discarded at 24 h, its batch stopped, discarded or given up) does not count: the next settle sends reminder `n+1`.
    Reminders an older daemon wrote under an id with no number never count.
  - **When it runs**: only at the end of a handled turn with nothing waiting (M-ORCH-1, `crates/engine-orchestrator/src/domain_orchestrator.rs::handled`)
    and in an idle `tick` with nothing pending, no usage pause, an account to select and `last_error` None
    (`tick_with_stop`). Never from a clock: `settle_overdue` now only steps what Alondra owes the nodes (`prompt`).
  - **Domain side**: `SettleSuggestion` accepts a discard from System (`crates/domain-model/src/checks.rs::suggestion`,
    responder `alondra`); `SettleStall(Unsettled)` never cancels or delivers: a node not delivered is told
    `UNSETTLED_INSTRUCT`, a delivery stays with the user unless they sent it back, which counts as not delivered (`crates/domain-rules/src/rules/stall.rs::settle_stall`). Past the limit no case opens:
    the task waits for the user (M-LIFE-4).
  - **Consequence**: with no handled turn, nothing the orchestrator owes moves (see F-ORCH-3 and F-ORCH-1).

### M-ORCH-6 · `Answer` deadline (what the orchestrator owes a task) — removed by #516

```toml state-machine
id = "M-ORCH-6"
code = []
removed = true
```

Removed at `68770a298`: `ANSWER`, `Action::Answer`, `settle_answers`, the `OrchestratorAnswers` port and
`orchestrator_inbox::overdue` no longer exist; what follows describes the audited commit. What replaced it is the
state rule of M-ORCH-5.
- **Kind**: implicit. The clock is `crates/daemon-engine/src/obligation_watch.rs::Seen`, `crates/daemon-engine/src/obligation_watch.rs::observe` (in memory); the actions are
  `orchestrator_inbox::overdue` (`action`), `stalled` (`apply`), `unanswered` (`crates/daemon-engine/src/obligation_watch.rs`), `unreviewed` (`crates/daemon-engine/src/obligation_watch.rs`).
- **Sequence per case**: overdue the first time -> a `Tell` reminder (a letter to the orchestrator) and the clock restarts
  (`enforce` `enforce`); overdue the second time -> `SettleStall(Instruct|Unsettled)` / `Withdraw` of the question /
  `SettlePlanReview(Unchanged)`.
- **Freezing**: only with the usage pause (`orchestrator_held` `observe`). An orchestrator blocked on an ambiguous-batch
  card does not freeze the clock (by design: "busy or failing").
- **Persistence and restart**: the clock goes back to zero; reminders already emitted (letters) survive.
- **Overlap**: phase 4 of the stalled-node recovery work replaces this deadline with `AnswerSkipped`.

### M-ORCH-7 · Replanning (`Owed::Replan`)

```toml state-machine
id = "M-ORCH-7"
code = ["crates/engine-orchestrator/src/orchestrator_inbox.rs::hand_replans"]
truth = ["derived"]
```

- **Kind**: implicit. **Defined in**: `crates/engine-orchestrator/src/orchestrator_inbox.rs::owed`, `plan_refused`, `dependency_cancelled`; the obligation in
  `crates/domain-model/src/ownership.rs::obligation_of`.
- A task that waits for a cancelled one, or whose launch plan was refused: at every "rest" (`rests`) of the orchestrator a
  letter `dependency-cancelled-<t>--<d>-<rest>` / `plan-refused-<card>-<rest>` is created, at most `REPLAN_REMINDERS` (3)
per subject; a batch that carried only such letters (`Run.replans_only`) is no rest. No deadline. See F-ORCH-2 (fixed).
- **Since #516** (at `68770a298`; `replans` `crates/engine-orchestrator/src/orchestrator_inbox.rs::replans`, `hand_replans` `hand_replans`,
  `plan_refused` `plan_refused`, `dependency_cancelled` `dependency_cancelled`): unchanged, one letter per rest. What changed is that a
  re-plan letter no longer keeps the rest of the inbox from being settled: `handled` reads what was waiting before it
  hands them (`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`). The loop of F-ORCH-2 was closed in phase 5 (above).

### M-ORCH-13 · New Tasks per turn of the orchestrator (`TURN_TASK_LIMIT`, added by #516)

```toml state-machine
id = "M-ORCH-13"
code = ["crates/domain-model/src/orchestrator_batch.rs::TURN_TASK_LIMIT", "crates/store-sqlite/src/batch_effects.rs::within_task_limit", "crates/engine-orchestrator/src/domain_orchestrator.rs::go_on_after_the_task_limit"]
truth = ["derived"]
```

- **Kind**: implicit, counted from the store. **Defined in** (at `68770a298`): `TURN_TASK_LIMIT` = 10 and the code
  `turn_task_limit` (`crates/domain-model/src/orchestrator_batch.rs::TURN_TASK_LIMIT`); `tasks_created_in` and `within_task_limit`
  (`crates/store-sqlite/src/batch_effects.rs::tasks_created_in`), checked before each batch command (`execute_from_batch`);
  `go_on_after_the_task_limit` (`crates/engine-orchestrator/src/domain_orchestrator.rs::go_on_after_the_task_limit`).
- **States per batch**: under the limit → at the limit (10 tasks whose `created_revision` is the revision of a
  committed `create_task` or `settle_suggestion` effect of that run). At the limit, a `CreateTask` or a
  `SettleSuggestion { NewTask }` is refused with `turn_task_limit` before any effect, unless the same command id and
  epoch were already committed (a replay of an interrupted turn, answered with its receipt). The check and the commit
  run under the same store lock, so two creates cannot both pass at 9.
- **After the turn**: if it created 10, Alondra tells the orchestrator to go on (`turn-task-limit-<run>`), a message
  that starts the next turn at once; that notice is added after `handled` read what was waiting, so it does not hold
  back the settle of the same `handled` (see H-ORCH-4).

### M-ORCH-8 · Retention of announcements (rule 10)

```toml state-machine
id = "M-ORCH-8"
code = ["crates/engine-orchestrator/src/domain_orchestrator.rs::handled", "crates/engine-kernel/src/domain_runtime.rs::announce_request_tasks"]
truth = ["derived"]
```

- **Kind**: implicit. `announce_request_tasks` runs only from `handled` (`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`); notices of the
  batch's cards are held while `orchestrator_batch_runs.ended=0` (`crates/store-sqlite/src/lib.rs::user_notices_in_open_passes`, filter in
  `crates/daemon-server/src/domain_delivery.rs::run`).

### M-ORCH-9 · Schedule (`Schedule`)

```toml state-machine
id = "M-ORCH-9"
code = ["crates/domain-model/src/schedule.rs::Schedule"]
truth = ["sqlite:schedules", "sqlite:schedule_paid_accounts", "sqlite:schedule_request_tools"]
```

- **Kind**: explicit (a validated struct). **Defined in**: `crates/domain-model/src/schedule.rs::Schedule`, `validate`.
- **Source of truth**: table `schedules` (+ `schedule_paid_accounts` for the paid-account grant,
  `crates/store-sqlite/src/provider_accounts.rs::SCHEMA`).
- **States**: enabled with `next_run`; enabled without `next_run` (a consumed Once); disabled; deleted (tombstone).
- **Invariants**: enforced: `!enabled => next_run=None`; deleted => disabled; valid interval and anchor.

### M-ORCH-10 · Scheduled run (`ScheduleRun` x `ScheduleLaunch`)

```toml state-machine
id = "M-ORCH-10"
code = ["crates/domain-model/src/schedule.rs::ScheduleRun", "crates/domain-model/src/schedule.rs::ScheduleLaunch", "crates/domain-model/src/schedule.rs::claim_launch", "crates/engine-sdk/src/domain_schedule_runner.rs", "crates/domain-model/src/schedule.rs::ScheduleLaunchState", "crates/domain-model/src/schedule.rs::ScheduleRunState"]
truth = ["derived", "sqlite:schedule_failed_launches", "sqlite:schedule_runs"]
```

- **Kind**: explicit, composite. **Defined in**: `crates/domain-model/src/schedule.rs::ScheduleLaunchState`, transitions `claim`, commands in
  `crates/domain-rules/src/rules/transition.rs::prepare_transition`, runner `crates/engine-sdk/src/domain_schedule_runner.rs::fail_run`.
- **States**: run: Launching -> Sent | Failed | Interrupted. Launch: Pending -> Dispatching -> Handed | Failed;
  Dispatching -> Uncertain (when the store is opened, `crates/store-sqlite/src/lib.rs::open`) -> Handed | Failed.
- **Composite with**: the task (agent_id/started), the card `problem-launch-<run>` (`crates/domain-rules/src/rules.rs::apply`), the retry run
  `retry-<run>` (`crates/engine-sdk/src/domain_schedule_runner.rs::retry_launch`), `schedule_failed_launches` (`crates/store-sqlite/src/repository.rs::remember_schedule_failed_launch`)
  and the admission queue (`Key::Run`).
- **Key guards**: only one `Launching` run per schedule (`crates/domain-model/src/schedule.rs::claim`); `claim_launch` only from Pending
  (`claim_launch`); `scheduled_launch_guard` requires a task without a node (`crates/domain-model/src/checks/scheduled_launch.rs::scheduled_launch_guard`).
- **Terminals**: Failed and Interrupted of the run; Handed/Failed of the launch. Interrupted consumes the slot without a
  card (by design).
- **Concurrency**: one loop (`run` `crates/domain-rules/src/rules/scheduled_launch.rs`); any error leaves with `?` and the daemon supervisor ends the process
  (`crates/alondrad/src/lib.rs::supervise_workers`). See F-ORCH-5.

### M-ORCH-11 · Automatic launch (`auto_launches`)

```toml state-machine
id = "M-ORCH-11"
code = ["crates/engine-sdk/src/auto_launch.rs::settle", "crates/engine-ports/src/journal.rs::claim_auto_launch", "crates/engine-ports/src/journal.rs::AutoLaunchState"]
truth = ["sqlite:auto_launches"]
```

- **Kind**: implicit. `launching` -> `launched` | `blocked(reason)`; deleted to retry (`crates/engine-sdk/src/auto_launch.rs::recover`, `crates/engine-sdk/src/auto_launch.rs::pass`,
  `crates/store-sqlite/src/lib.rs::AUTO_LAUNCHES`, `crates/store-sqlite/src/lib.rs::keep_attachment_at`). It belongs mostly to admission; its race with `create_task` is gone since
  the task carries its priority from its creation (F-ORCH-8, fixed).

### M-ORCH-12 · Legacy reducer `core::orchestrator`

```toml state-machine
id = "M-ORCH-12"
code = ["crates/core/src/orchestrator.rs::Phase", "crates/core/src/orchestrator.rs::validate", "crates/core/src/orchestrator.rs::apply"]
truth = ["derived"]
states = "crates/core/src/orchestrator.rs::Phase"
variants = ["Idle", "Starting", "Running", "Compacting", "Failed"]
```

- **Kind**: explicit. `Phase { Idle, Starting, Running, Compacting, Failed }` with `validate/apply`
  (`crates/core/src/orchestrator.rs::Phase`, `crates/core/src/orchestrator.rs::Transition`). The current executor does not use it (only `NODE_ID`); it remains as an old view
  event (`crates/core/src/event.rs::Event`). It is a duplicate machine that no longer describes the real one: any read of
  `view.orchestrator` contradicts `orchestrator.json`. No reachable finding of its own.

### Findings

#### F-ORCH-1 · A daemon restart in the middle of a batch stops the orchestrator until the user answers a card
**Status**: FIXED in `2fc1e9349` (G3, #520). A batch cut by the daemon's own stop (`note_shutdown` on SIGTERM, a new release or a handover writes `cut_by_shutdown`) resumes without a card through `startup_recovery`; a batch cut without that mark keeps the conservative card. Tests: `engine-orchestrator` `recovery_decisions::a_batch_cut_by_the_daemons_stop_*` and `…::a_batch_cut_without_the_daemons_stop_still_asks_before_anything_runs_again`.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium: batches are frequent (every request, reminder or case) and the daemon restarts on every version · **Overlap**: the provider adapters work (phase 6) moves the orchestrator onto the adapters (it may touch this recovery): the evidence is NEW. Not in open issues. `git log` of the file shows no fix after d3dcbf2c9, which introduced `cold_batch`.
**Status**: still holds at `68770a298`: #516 does not touch recovery. Its impact changed: the last sentence of
"Impact" below ("`Answer` deadlines do keep running") is no longer true. With the `Answer` deadline gone (M-ORCH-6),
while the orchestrator stays Ambiguous (`tick` leaves at `active_run.is_some()`, `crates/engine-orchestrator/src/domain_orchestrator.rs::bind_session`)
nothing settles what it owes the nodes either: their questions, suggestions, stopped-node cases and held plan reviews
wait for the user's answer to the batch card. That answer has a visible owner, so no separate finding; it is the
counterpart of H-ORCH-3, which no longer happens.
- **Invalid state/transition and broken invariant**: the orchestrator stays Ambiguous (`active_run` + `last_error`,
  `failure=Interrupted`) with a `problem-orchestrator-<run>` card for the user, caused by a technical fact of Alondra's
  own (its restart), and processes no request until that answer. It breaks the product rule that stalls are fixed by
  Alondra and never become a user card, and the claim of the test at `crates/engine-orchestrator/src/domain_orchestrator.rs::a_failed_execution_is_ambiguous_until_acknowledged_and_resolved_at_restart` ("A daemon restart
  during an execution resolves it without the user"), which only exercises `recover()`, a path the real startup does not
  take for current batches.
- **Evidence**:
  1. Every batch is claimed with a selection: `claim_selected_orchestrator_batch(..., Some(&selection))`
     `crates/engine-orchestrator/src/domain_orchestrator.rs::tick_with_clock` (writes `orchestrator_batch_runs.selection`, `crates/store-sqlite/src/lib.rs::claim_selected_orchestrator_batch`);
     the in-memory `runs` receives the run `drop`.
  2. Neither SIGTERM nor the handover closes the batch: `crates/alondrad/src/lib.rs::supervise` exits without touching the executor.
  3. Startup: `run` -> `startup_recovery` (`crates/engine-orchestrator/src/domain_orchestrator.rs::run`) -> `repair_incomplete` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`). The
     active run appears in `unfinished_orchestrator_batches` (`crates/store-sqlite/src/batch_recovery.rs::unfinished_orchestrator_batches`, `r.run=?2`).
  4. With no decision, `dispatching` attempts -> `unresolved` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`); not `handed`, not `ended`;
     `last_error` None.
  5. `confirmed_batch_effects` with `admitted=[]` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`): if there was a `started` operation, it already
     fails here with a card; if not, it goes on.
  6. `cold_batch` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`): `!automatic` (dispatching attempts), `selection.is_some()`, `!batch.ended`, no
     handoff, `runs` empty after the restart, and `batch_completed` false unless the final report already arrived
     (`crates/store-sqlite/src/batch_effects.rs::batch_completed`).
  7. `recorded_stop = Interrupted("The daemon restarted without a durable terminal report...")` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`) ->
     `failed(..., Some(problem))` (`crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`) -> `failed_batch` stores Ambiguous and raises the card
     (`crates/engine-orchestrator/src/domain_orchestrator.rs::failed_batch`).
  8. From then on `tick` leaves at `tick_with_clock` (`active_run.is_some()`); the watchdog is suspended (`crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs::watchdog_due`).
- **Minimal sequence**:
  1. A new request arrives.
  2. The orchestrator claims the batch and its model works.
  3. An update (or any restart) happens before the result.
  4. The daemon starts: an "interrupted batch" card goes to the user.
  5. New requests wait unprocessed until the user picks "continue" or "retry".
- **Impact**: all new orchestrator work (requests, replans) stops because of a routine restart; the user gets a technical
  card. `Answer` deadlines do keep running (M-ORCH-6).
- **Deterministic test and ablation**: engine-orchestrator, no host: seed like
  `crates/engine-orchestrator/src/domain_orchestrator/tests/recovery_decisions.rs::batch_with_confirmed_effect(f, true)` but without a confirmed effect:
  `claim_selected_orchestrator_batch` with a selection and a stored `Runtime{active_run}`; open a new `DomainRuntime` over
  the same HOME (like `restarted` at `legacy_confirmed_batch_without_selection_resolves_on_startup_and_new_requests_proceed`) and call `startup_recovery()`. Expected: no `problem-orchestrator-*`
  interaction, `active_run` None and the batch offered again or passed on as a handoff. Today: card and Ambiguous.
  Ablation: removing the `or_else(cold_batch...)` at `crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete` makes it pass.
- **Expected fix and files**: a cold batch with no uncertain operations resolves without the user: confirmed effects ->
  handoff; no effects -> `reconcile_orchestrator_batch(Retryable)`. Only a `started|uncertain` operation justifies asking.
  Files: `domain_orchestrator/recovery.rs`, the test at `crates/engine-orchestrator/src/domain_orchestrator.rs::a_failed_execution_is_ambiguous_until_acknowledged_and_resolved_at_restart` (it should use `startup_recovery`).

#### F-ORCH-2 · Replanning reminders feed themselves: one batch per reminder, without end
**Status: FIXED** in #553, with the default decision. A batch whose messages were all re-plan reminders
(`only_replan_reminders`, stored as `Run.replans_only`) does not count as a rest, so a reminder no longer starts the batch
that hands the next one; and each subject (task and cancelled dependency, or refusal card) is handed at most
`REPLAN_REMINDERS` (3) times. Past it the task keeps its factual state («“X” was cancelled · the orchestrator decides what
happens to it») and no batch is spent on it until what it waits on changes. Tests:
`orchestrator_inbox::tests::a_replan_the_orchestrator_never_decides_starts_a_bounded_number_of_batches` and
`only_a_batch_of_nothing_but_replan_reminders_is_no_rest`; `a_wait_for_a_cancelled_task_is_handed_back_…` and the engine
test of refused plans now stop at the third reminder.
**Class**: CONFIRMED · **Severity**: S2 (duplicated work) · **Probability**: low-medium: it depends on the model not complying or its action being rejected (for example a plan that `update_launch_plan` keeps rejecting) · **Overlap**: the note in `docs/architecture/task-states.md` ("Waiting for a cancelled task advances only when the orchestrator is idle and nothing fails; a task will give it an owner and a deadline") addresses the opposite problem; this loop is NEW evidence.
**Status**: still holds at `68770a298`. #516 kept `replans` per rest number (`crates/engine-orchestrator/src/orchestrator_inbox.rs::replans`,
`plan_refused`, `dependency_cancelled`) and `hand_replans` after every turn (`crates/engine-orchestrator/src/domain_orchestrator.rs::tick_with_clock`, `go_on_after_the_task_limit`): every rest still creates
a new letter, which is a pending message that starts another turn. #516 only stopped those letters from blocking the
settle of everything else (`tick_with_clock`). Refreshed refs: `rested` `rested`; the idle `tick` hands them too (`bind_session`, `tick_with_clock`).
- **Invalid state/transition and broken invariant**: a life loop without progress. Every batch that ends "rests"
  (`rests+1`), and every rest creates a new reminder, which is a message to the orchestrator, which triggers another batch.
  If the orchestrator does not decide (or its decision is rejected), model batches are launched without limit.
- **Evidence**:
  1. `handled` -> `rested` (`crates/engine-orchestrator/src/domain_orchestrator.rs::rested`, `rested`) -> `hand_replans` (`handled`); also `failed`
     (`failed`).
  2. `replans(state, rest)` (`crates/engine-orchestrator/src/orchestrator_inbox.rs::replans`): an id with the rest number, `inbox_card(..., rest as u32)`
     (`dependency_cancelled` cancelled dependency, `plan_refused` refused plan); the new id does not exist -> `Step::Tell`.
  3. `carry_out` -> `PublishInformation` from System to Orchestrator (`crates/engine-ports/src/runtime.rs::tell_command`)
     -> effect `NotifyOrchestrator` (`crates/domain-rules/src/rules.rs::apply`) -> pending message.
  4. `handled` sees the pending message and leaves (`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`); the `run` loop wakes on the change
     (`run`) and `tick` claims a new batch (`tick_with_clock`).
  5. Nothing limits it: the test at `crates/engine-orchestrator/src/orchestrator_inbox.rs::rest` fixes "one more at each rest" and does not simulate the
     reminder being the cause of the rest.
- **Minimal sequence**:
  1. A and B exist; B depends on A.
  2. The user cancels A.
  3. Reminder 1 -> batch 1; the orchestrator does not call `set_dependencies`/`cancel_task` (or the call is rejected).
  4. Batch 1 ends -> reminder 2 -> batch 2 -> ...
- **Impact**: unbounded token spend and a busy orchestrator; the task still does not get decided.
- **Deterministic test and ablation**: orchestrator_inbox, pure domain with `wiring::open`: `pair_of_tasks`; repeat N times a
  "batch that does nothing": take the orchestrator's pending messages, mark them `handed`, `rest(&domain)`. Assert that the
  number of new messages for the orchestrator stays bounded (for example at most 1 per external event). Today it grows
  with N. Ablation: with `rest as u32` changed to a fixed number it stops growing.
- **Expected fix and files**: a rest caused only by replanning reminders does not generate another; or growing spacing; or
  after K reminders with no change, a factual task state (no card). Files: `orchestrator_inbox.rs` (`replans`,
  `hand_replans`), `domain_orchestrator.rs` (`handled`).

#### F-ORCH-3 · After 24 h of launch failures, requests are left untreated and the watchdog restarts in vain every 5 min
**Status**: FIXED in `2fc1e9349` (G3, #520). With no message left to retry, `tick` clears the launch failure and settles; the watchdog is suspended while a start's backoff waits. Tests: `tests::a_request_whose_message_expired_during_failed_starts_goes_back_to_the_orchestrator`, `watchdog::tests::the_watchdog_waits_out_a_failed_starts_backoff`.
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low (24 consecutive hours of launch failures) · **Overlap**: none known.
**Status**: still holds at `68770a298`, and #516 widened its impact (new evidence, same root cause and fix group G3).
In the "failed with no exit" state `tick` discards the expired messages (`crates/engine-orchestrator/src/domain_orchestrator.rs::tick`), finds
nothing pending, hands the re-plans and skips `settle` because `last_error` is set (`tick_with_stop`); no batch runs, so
`handled` never settles either (`handled`). Before #516 the `Answer` deadline of `obligation_watch` still settled
what the orchestrator owed the nodes after 10 + 10 minutes, busy or failing. Since #516 nothing does: the policy
enforces only `HandInput` and `Wake` (`crates/domain-model/src/obligation_policy.rs::enforced`). So a node's question to the
orchestrator is never reminded nor withdrawn (its node stands still), a stopped node's case is never settled, a
suggestion never discarded and a held plan review never released, for as long as the state lasts; the only way out is
the user cancelling each task. The same holds during the 24 hours of failures before it, only bounded by the
provider coming back. Test addition: in the test below, also create a node's question to the orchestrator before the
messages expire, and assert that after `tick` it is reminded (an `UnansweredNotice` card) or withdrawn; today neither
happens. The model test cannot show it: its orchestrator always ends a handled turn (M-LIFE-14).
- **Invalid state/transition and broken invariant**: "Failed with no exit" (M-ORCH-1): `active_run=None`,
  `last_error=Some`, `failure=Launch`, no pending messages. No transition leaves it except a new message from another
  source; open requests without a task receive no reminder or card, and the orchestrator status command shows `failed`
  with no actions (`can_retry` and `can_cancel` false).
- **Evidence**:
  1. Launch failure: `failed_batch` without a problem leaves `last_error`, `failure=Launch` and the attempts
     `retryable` (`crates/engine-orchestrator/src/domain_orchestrator.rs::failed_batch`).
  2. On the next event, `tick` discards the messages older than 24 h (`tick_with_clock`, TTL `crates/engine-ports/src/journal.rs::ORCHESTRATOR_MESSAGE_TTL_MS`, SQL
     `crates/store-sqlite/src/lib.rs::discard_expired_orchestrator_messages`).
  3. With no pending messages or resolutions: `hand_replans` and `settle` run only `if runtime.last_error.is_none()`
     (`ReadTransaction`). `last_error` is cleared only in `handled`, `acknowledge`, `retry`, `recover` and a new claim (`add_history_step`),
     which does not happen.
  4. Watchdog: requests without a task exist and `Launch` does not suspend it (`crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs::watchdog_due`) -> it fires after
     5 min, `startup_recovery` does nothing, it clears `retry_at` (`supervised_tick_at`) and re-arms: this repeats every 5 min.
  5. `status`: `phase=failed`, `can_retry = active_run && last_error` = false, `can_cancel` = false (`crates/engine-orchestrator/src/domain_orchestrator/watchdog.rs`).
- **Minimal sequence**:
  1. A request R arrives.
  2. The orchestrator does not start for 24 h (no host, provider error) and keeps retrying with `Launch` failures.
  3. On the next tick, R's message expires.
  4. The provider comes back: there is no batch; R stays open without a task until another request or case brings a
     message.
- **Impact**: user requests with no result or card (the inbox is the channel for every request); the log fills with watchdog
  restarts.
- **Deterministic test and ablation**: engine-orchestrator, no host: store `Runtime{last_error:Some, failure:Some(Launch),
  retry_at:Some(past)}`, create a request, put its message in `retryable` and its time more than 24 h back with
  `set_message_created_at_for_test`; `tick`. Expected: `last_error` clear and `request-unsplit-<r>-1` (or a batch).
  Today: nothing changes. Ablation: removing the condition at `account_usage_and_explicit_user_waits_do_not_trigger_the_watchdog` makes it pass.
- **Expected fix and files**: with no messages to retry, a launch failure stops blocking settlement (clear `last_error` when
  the last claimed message is discarded, or settle anyway); the watchdog does not restart for a legitimate backoff.

#### F-ORCH-4 · A scheduled launch that did start is considered failed after a restart, and answering the card cancels the live task
**Status**: FIXED in `2fc1e9349` (G3, #520). `recover_uncertain` records the launch Handed to the node a task already has; `answer_failed_launches` leaves such a task alone. Tests: `engine-sdk` `domain_schedule_runner::tests::a_launch_cut_after_its_node_was_admitted_is_handed_to_that_node_and_answering_never_cancels_it`, `…::answering_a_failed_launch_card_leaves_a_task_that_got_its_node_running`.
**Class**: CONFIRMED (the displayed state is inferred; the chain failure -> card -> cancellation is read end to end) · **Severity**: S2 · **Probability**: low (a window of seconds during host start, coinciding with a restart) · **Overlap**: none.
- **Invalid state/transition and broken invariant**: run `Failed` + `problem-launch-<run>` ("could not start") over a task
  that was admitted with a node and a running host. Both options of the card cancel that task, and "Try again" also
  launches a second execution.
- **Evidence**:
  1. `dispatch_pending`: `ClaimScheduleLaunch` (Dispatching) `crates/engine-sdk/src/domain_schedule_runner.rs::dispatch_pending` -> `launch_through_sdk` `launch_through_sdk`
     -> `sdk_owner::launch` -> `start_bound` confirms `AdmitExecution` in the domain (`crates/engine-sdk/src/sdk_owner.rs::start_bound`)
     and then starts the host (`start_bound`).
  2. `RecordScheduleLaunchHanded` comes afterwards (`crates/engine-sdk/src/domain_schedule_runner.rs::dispatch_pending`). If the daemon dies between 1 and 2,
     when the store opens Dispatching -> Uncertain (`crates/store-sqlite/src/lib.rs::open`); the task already has a node and the
     daemon adopts or launches it (`crates/engine-sdk/src/sdk_owner.rs::provider_capabilities`, "a daemon that ended right after admitting it").
  3. `run_cycle` -> `recover_uncertain` (`crates/engine-sdk/src/domain_schedule_runner.rs::recover_uncertain`) -> `fail_run` without checking whether the task
     has a node.
  4. `RecordScheduleRunFailed` accepts Uncertain (`crates/domain-model/src/schedule.rs::record_failed`) and, with the task open, inserts the card and
     `NotifyUser` (`crates/domain-rules/src/rules.rs::apply`).
  5. `answer_failed_launches`: "retry" -> `retry_launch` creates `retry-<run>`; "seen" -> `(true,false)`; in both cases
     `CancelTask` of the original task (`crates/engine-sdk/src/domain_schedule_runner.rs::answer_failed_launches`).
  6. The tests cover only the task without a node (`pending_resumes_but_dispatching_becomes_uncertain_after_restart`, `an_uncertain_launch_fails_its_run_at_once_and_is_retried_once_on_request`: "nothing is assigned the uncertain run's
     task").
- **Minimal sequence**:
  1. The time of a schedule arrives.
  2. The launch is claimed and the execution admitted.
  3. The daemon restarts (an update) while the host starts.
  4. The host is adopted and the node works.
  5. "Scheduled task ... could not start" appears.
  6. The user picks any option: the live task is cancelled (and with "Try again" another one is launched).
- **Impact**: loss of work in progress and duplicated work; a false visible state.
- **Deterministic test and ablation**: engine-sdk, `domain_schedule_runner` with its `Fixture`, no host: `claim` +
  `finish_claim` + `ClaimScheduleLaunch`; admit the task to an agent with domain commands (`RegisterAgent` + the admission
  `start_bound` uses); reopen with `Fixture::open` and `run_cycle`. Expected: launch Handed with that agent, no
  `problem-launch-*`. Today: run Failed and a card. Ablation: with the fix in `recover_uncertain` reverted the test fails.
- **Expected fix and files**: `recover_uncertain` checks the task: with `agent_id`, it records `RecordScheduleLaunchHanded`
  with that agent; only without a node does the run fail. `answer_failed_launches` never cancels a task with a node. File:
  `domain_schedule_runner.rs`.

#### F-ORCH-5 · A non-domain error in the schedule runner stops the whole daemon; with an unreadable `options.toml` it enters a restart loop
**Status**: FIXED in `2fc1e9349` (G3, #520). Unreadable settings leave the run Pending with the refusal `launch_failed` and its reason in the detail; `run_cycle` isolates each run's failure and only storage errors stop the worker. Test: `engine-sdk` `domain_schedule_runner::tests::unreadable_settings_leave_a_pending_run_waiting_with_its_reason_and_the_runner_going_on`.
**Class**: CONFIRMED for the propagation; the concrete trigger requires "non-modern" options (no connected providers and no model controls), so that the execution has no `selection` · **Severity**: S1 (everything stopped) · **Probability**: low · **Overlap**: none.
- **Invalid state/transition and broken invariant**: the daemon process ends because of a recoverable failure of a scheduled
  execution; on return, the same Pending execution brings it down again.
- **Evidence**:
  1. `run` uses `run_cycle(...).await?` (`crates/engine-sdk/src/domain_schedule_runner.rs::run`); the supervisor does `bail!` with "Schedule
     worker failed" and the daemon exits (`crates/alondrad/src/lib.rs::supervise_workers`).
  2. In `dispatch_pending`, without `selection` the account is chosen with `choose_for_launch`, which tolerates broken
     options (`crates/daemon-engine/src/accounts.rs::choose_for_launch`, `unwrap_or_default`); with a slot in the queue, `options_at(home)?`
     (`probe_current_codex`) fails if `options.toml` cannot be parsed or `options.pending` exists
     (`crates/engine-ports/src/options.rs::options_at`).
  3. The execution is still Pending (not yet claimed) and is retried at every start.
  4. Other equally hard exits: non-ordinary errors of `ClaimScheduleLaunch` (`crates/engine-ports/src/options.rs`), of `RecordScheduleLaunchHanded`
     (`crates/engine-ports/src/options.rs`) and of the slot claim (`crates/engine-ports/src/options.rs`). A storage error in `RecordScheduleLaunchHanded` brings the daemon down
     right after launching, which is the entry of F-ORCH-4.
- **Minimal sequence**:
  1. A scheduled execution is left Pending waiting for a slot.
  2. `options.toml` becomes unreadable (a manual edit).
  3. A slot frees up: the daemon exits.
  4. launchd starts it; step 3 repeats.
- **Impact**: the whole daemon goes down and keeps going down until someone fixes the file, with no visible hint in the app.
- **Deterministic test and ablation**: engine-sdk, doubles of the queue and of accounts: a Pending execution with options
  without `connected`, write an invalid `options.toml` and call `run_cycle`. Expected: `Ok` and the execution Pending with
  its reason (or `fail_run`). Today: `Err`. Ablation: with the `?` at `crates/engine-ports/src/options.rs` reverted, it fails.
- **Expected fix and files**: option and launch failures in `dispatch_pending` are treated like those of `prepare_sdk`
  (`not_started` + reason, or `fail_run`); `run` records the error of a cycle and continues, except for storage errors if
  that policy is kept.

#### F-ORCH-6 · The orchestrator's progress marks have done nothing since #277
**Status**: FIXED in `2fc1e9349` (G3, #520). The six call sites count progress with `note_orchestrator_progress`; the read is `#[must_use]`. Test: `engine-kernel` `batch_operations::tests::admitting_and_finishing_a_tool_operation_each_count_as_orchestrator_progress`.
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low · **Overlap**: none.
**Status**: still holds at `68770a298`: `handled` still calls the read `self.domain.orchestrator_progress()` as a
statement (`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`); #516 moved the lines around it, not the call.
- **Invalid state/transition and broken invariant**: the watchdog measures progress with a counter that batch claim, host
  start, `handled`, recovery and the start and end of each tool operation no longer increment.
- **Evidence**: #277 (4f5e920d5) renamed the incrementer to `note_orchestrator_progress` and reused `orchestrator_progress()`
  as the read (`crates/engine-kernel/src/domain_runtime.rs::note_orchestrator_progress`). They still call the read as a statement:
  `crates/engine-orchestrator/src/domain_orchestrator.rs::tick_with_clock`, `crates/engine-orchestrator/src/domain_orchestrator.rs::handled`, `crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`, `crates/engine-kernel/src/domain_runtime/batch_operations.rs::finish`, `crates/engine-kernel/src/domain_runtime/batch_operations.rs::begin_tool_operation`.
  Only provider reports count (`crates/engine-kernel/src/domain_runtime.rs::publish_batch_report`) and commands that change something (`execute_bearer_once`).
- **Impact**: today it is covered by the provider stream events; a long tool call with no events is measured from the last
  event, not from its admission.
- **Deterministic test and ablation**: engine-kernel: `batch_operations::execute` with a job held by a channel; assert that
  `orchestrator_progress()` grew after admission and after the end. Today it does not grow. Ablation: going back to
  `note_...` makes it pass.
- **Expected fix and files**: call `note_orchestrator_progress()` at those points (or delete the calls if they should not
  count).

#### F-ORCH-7 · An accepted cancellation (HTTP 200) can be lost: `orchestrator.json` is written without a lock from two threads
**Status**: FIXED in `2fc1e9349` (G3, #520). One writer at a time through `Orchestrator.record`; the cancel and the host's start are locked read-change-write. Test: `tests::the_hosts_start_holds_the_record_from_its_read_to_its_write_so_a_cancel_cannot_land_in_between` (a write hook checks the lock is held at the write, so a cancel waits; no threads or sleeps).
**Class**: CONFIRMED (a concrete interleaving; a very narrow window) · **Severity**: S3 · **Probability**: very low · **Overlap**: none.
- **Invalid state/transition and broken invariant**: `cancel` answers 200 and the batch goes on; it breaks rule 5 ("An
  acknowledged command had an effect").
- **Evidence**: `mark_spawned` does `load` -> `run.spawned=true` -> `store` (`crates/engine-orchestrator/src/domain_orchestrator.rs::store`) from the
  provider thread; `cancel` (HTTP, `cancel` through `decide` `decide`) does `load` -> `cancel_requested=true` ->
  `save`. Neither takes a lock. The `cancel` future only reads the file (`tick_with_clock`).
- **Minimal sequence** (interleaving): A (`mark_spawned`) loads with `cancel_requested=false`; B (`cancel`) loads, sets true
  and saves; A saves its copy with false. The batch is not cancelled.
- **Impact**: the user's order is lost silently.
- **Deterministic test and ablation**: `Injected::fail_writes` with a hook that, on the first `runtime_write` after the claim,
  calls `executor.cancel(run)` and returns `Ok` (a barrier without sleeps); after the batch, `BatchEnd::Cancelled`. Today it
  ends `Handled`.
- **Expected fix and files**: a lock (a Mutex in `Orchestrator`) around each load-modify-save, or `cancel_requested` kept
  outside the file.

#### F-ORCH-8 · `create_task` carries no priority and automatic launch wakes in the same commit (issue #352)
**Status: FIXED** in #553. `Command::CreateTask` has `priority` (`TaskPriority`, `#[serde(default)]` so commands
recorded before read back as normal), stored on the task in the creating commit; the MCP `create_task` tool takes it and
the orchestrator skill says to pass it there; `set_priority` only changes it later. Test:
`auto_launch::tests::a_task_created_with_a_high_priority_takes_the_next_free_slot_before_an_older_one` (without the fix
the older normal task takes the slot).
**Class**: CONFIRMED (confirms #352 with paths) · **Severity**: S3 · **Probability**: medium · **Overlap**: issue #352 (new path evidence, same failure). #350 (moving tasks with create_task + cancel_task): no new evidence.
- **Evidence**:
  1. `Command::CreateTask` has no priority (`crates/domain-model/src/command.rs::Command`).
  2. `set_priority` is another call (`crates/cli-mcp/src/mcp.rs::orchestrator_domain_tools`).
  3. `auto_launch::run` wakes on every domain change (`crates/engine-sdk/src/auto_launch.rs::run`) and launches by the current
     `task.priority` (`pass`).
- **Impact**: with a free slot, a task meant to be "low" starts before its priority arrives.
- **Deterministic test and ablation**: domain + `auto_launch::pass` with doubles; `CreateTask` and, before `SetPriority`, a
  `pass`: today the task is launched.
- **Expected fix and files**: priority in `CreateTask` (and in the tool).

### Hypotheses

#### H-ORCH-1 · Notices held without end (rule 10)
The cards to the user from a batch that ended "interrupted with confirmed effects" or "limit with effects" stay with
`ended=0` (handoff; `crates/engine-orchestrator/src/domain_orchestrator/recovery.rs::repair_incomplete`) and their notice is held (`crates/alondrad/src/lib.rs`) until a later batch ends `Handled`
(`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`). With the orchestrator failing continuously, the phone never receives that question.
Missing: check whether the app's inbox shows it anyway (then the damage is limited to the notice) and whether any other path
calls `finish_batch`.

#### H-ORCH-2 · Watchdog during a long tool
With requests without a task, a tool that lasts more than 5 min without stream events (for example `launch` creating a
worktree on a slow disk) makes the watchdog kill the host in the middle of the batch (`crates/engine-orchestrator/src/domain_orchestrator/tests/watchdog.rs::watchdog_restart_recovers_a_legacy_run_instead_of_repeating_its_idle_guard`). Missing: check
whether any orchestrator tool can last that long.

#### H-ORCH-3 · `Answer` deadline with the orchestrator blocked
With the orchestrator Ambiguous (for example because of F-ORCH-1), the clock does not freeze (`crates/daemon-engine/src/obligation_watch.rs::observe`):
after 20 min Alondra settles cases and withdraws questions that the orchestrator could not even see. This is the design
("busy or failing"), but combined with F-ORCH-1 it turns a restart into automatic decisions. It overlaps phase 4 of
the stalled-node recovery work (`AnswerSkipped`). Missing: an end-to-end run of F-ORCH-1 followed by the deadline.
**Status**: no longer reachable since #516 (commit `e10b2839e`): there is no `Answer` deadline any more
(`crates/domain-model/src/obligation_policy.rs::deadline` at `68770a298`; `obligation_watch` has no `Action::Answer`), and Alondra
settles what the orchestrator owes only after a turn of it ends handled, from reminders a handled batch was handed
(M-ORCH-5). The opposite now holds: while the orchestrator is blocked, nothing settles (F-ORCH-1 status, F-ORCH-3
status).

#### H-ORCH-4 · A turn cut by the task limit lets Alondra settle what that turn was reminded of
Added at `68770a298` (#516).
What is claimed: a turn is handed a reminder (for example `question-unanswered-<q>-1`) together with work that needs
more than 10 new Tasks. At the eleventh create the store refuses with `turn_task_limit`, whose text tells the
orchestrator to end the turn (`crates/store-sqlite/src/batch_effects.rs::within_task_limit`). If it obeys before it gets to the reminded
item, the batch ends `Handled`: its messages become `handed`, so the reminder counts as read
(`crates/store-sqlite/src/lib.rs::cancel_reasons`; `crates/engine-orchestrator/src/orchestrator_inbox.rs::Reminded`). `handled` read `waiting` before adding the
"go on" notice (`crates/engine-orchestrator/src/domain_orchestrator.rs::handled`), so with nothing else pending it settles at once (`handled`): the
question is withdrawn and its node told to decide alone, the suggestion discarded, the stopped node's case settled by
Alondra, the held plans released unchanged, although the orchestrator was stopped mid-turn by Alondra's own limit and
its next turn, started by the notice, would have handled them. Severity if confirmed: S2 (decisions taken by Alondra
that the orchestrator was about to take; a discarded suggestion is lost). Missing to confirm: whether the model, told
to end the turn, ends it before settling the other items of the batch (model behaviour, not code); the code path above
has no guard against it. Proposed test: engine-orchestrator with the orchestrator double: a batch with a reminder and a
scripted turn that creates 11 tasks and then ends; assert the reminded question is not withdrawn by that `handled`
(for example, a turn that hit the limit does not count as having read its reminders). Ablation: drop that rule.

## Agent hosts and providers (`PROV`)

Scope: the Node agent host (`agent-host/`: `persistent-core.ts`, `session.ts`, `host-session.ts`, `channel.ts`, `journal.ts`, `bootstrap.ts`, `persistent-main.ts`, `codex-main.ts`, `awake-clock.ts`, parts of `codex-session.ts` and `frame.ts`, plus `PERSISTENCE.md` and `README.md`). On the Rust side: `crates/provider-claude/src/wire.rs` (`Connection`), `adapter.rs` (prepare, send, reconcile), `normalizer.rs` (checkpoint, decisions, capabilities, `rate_limit_event`); `crates/provider-codex/src/normalizer.rs` (checkpoint and `fold`) and `ended.rs`; `crates/agent-protocol/src/correlation.rs`; `crates/agent-runtime/src/owned_host.rs` (`launch_through`, `claim`, `end_holders`, connection); `crates/agent-application/src/lib.rs` (`stage_observation`); `crates/store/src/controls.rs` and `commit_seals.rs`/`lib.rs` (`accept_observation`); in `crates/engine-sdk/src/sdk_owner.rs` only the parts that touch the host protocol (`take_host_into`, `lost`, `end_dead_host_claims`, `Driver::control`, `Driver::dispatch`, `step_once`, `settle_release`, `commit_observation`); `crates/core/src/accounts.rs`, `crates/core/src/usage.rs` (`record`, `ran_out`), `crates/daemon-engine/src/accounts.rs` (`check_current`, probe fence) and `usage_probe.rs` (`measure_account`, `record_limit`).

Vocabulary: the "host" is the Node process (`agent-host`) that holds the native session. The "owner" is the Rust side that drives it with a generation number (`owner_generation`). A "lane" is an authenticated connection to the host socket.

Covered by other areas and only linked here: per-task host ownership, the `Owner` thread loop and node close (ENGINE, M-ENGINE-4/5/10); `lifecycle_dispatches` and the observation journal in the store (STORE, M-STORE-4/5); cards and decision callbacks of the domain (`crates/domain`).

### Reviewed without finding

Read only superficially, with no finding to report; this is pending coverage, not a statement that nothing is wrong:
- `crates/provider-codex/src/adapter.rs` and `wire.rs`
- `codex-session.ts` outside the parts cited above
- `provider-conformance`
- `codex-protocol`
- the host model (`provider-claude/model/fake_claude_host.rs`)

### M-PROV-1 · Host folder and its `host.lock`

```toml state-machine
id = "M-PROV-1"
code = ["crates/agent-runtime/src/owned_host.rs::launch_through", "crates/agent-runtime/src/owned_host.rs::claim", "crates/agent-runtime/src/owned_host.rs::end_holders", "agent-host/bootstrap.ts::loadBootstrap"]
truth = ["file:host.lock"]
```

- **Kind**: implicit, on disk. **Defined in**: `crates/agent-runtime/src/owned_host.rs::launch_through` (`launch_through`), `claim` (`claim`), `end_holders` (`end_holders`), `connect_identity` (`connect_identity`); `agent-host/bootstrap.ts::releaseBootstrap` (`loadBootstrap`, `assertBootstrap`, `prepareSocket`, `releaseBootstrap`); `agent-host/persistent-main.ts::unadoptable` and `agent-host/codex-main.ts::unadoptable` ("unadoptable" watchdog); `crates/engine-sdk/src/host_folders.rs::remove` (folder deletion).
- **Source of truth**: the `flock` on the inode of `state_dir/host.lock` (alive = someone holds it) and its content (bootstrap JSON). **Copies and derivatives**: the `stopped-by-alondra` mark, the `uncertain` file, the socket `s`, `outbox`/`outbox.next`. The daemon keeps no copy in SQLite: it decides by the lock.
- **States**:

| State | Encoding |
|---|---|
| Absent | no folder, or no `host.lock`, or it is empty (`claim` returns `Retained::Absent`, `crates/engine-sdk/src/host_folders.rs`) |
| Preparing | the daemon holds the lock and writes the bootstrap (`EMPTY_SHA256`); `Preparing::held` protects the folder |
| Alive (Held) | the host process holds the lock inherited through stdin; `claim` returns `Retained::Held` (`crates/engine-sdk/src/host_folders.rs`) |
| Ended | lock free and bootstrap not empty: `claim` takes it and returns `Retained::Ended(EndedHost)` with the lock in the daemon's hand (`Claimed`, `crates/engine-sdk/src/host_folders.rs`) |
| Unadoptable | the lock inode lost its name (`nlink==0`): the host kills its group with SIGKILL (`agent-host/persistent-main.ts::main`) |
| Deleted | `host_folders::remove` after `claim` returned something other than Held (`crates/engine-sdk/src/host_folders.rs::remove`) |

- **Transitions**:

| From | Event [guard] | To | Effect |
|---|---|---|---|
| Absent | `launch_through` [requires `len()==0`, `EMPTY_SHA256`] | Preparing | bootstrap written |
| Preparing | `spawn` | Alive | the `File` is passed as stdin |
| Preparing | failure before launch | Absent | `set_len(0)` (`a_nodes_folder_goes_when_its_host_ends_and_no_task_that_goes_on_claims_it`) |
| Alive | process exits | Ended | the kernel releases the lock |
| Alive | `end_holders` | Ended | TERM to each holder, wait for exit without a clock, KILL the group (`crates/engine-sdk/src/host_folders.rs`) |
| Ended | claimed by the daemon | Deleted, or relaunch in another folder | |

- **Rejected**: launching over a non-empty bootstrap (`"retained host bootstrap requires reconciliation"`, `EMPTY_SHA256`); changed inode, link count other than 1, different owner or mode (typed error `refused`); deleting while the lock is held (silently skipped).
- **Terminals**: Deleted. Ended is never reopened: a new host uses another folder instance (`sdk-<instance>`, `crates/engine-sdk/src/host_folders.rs`).
- **Invariants**: enforced: one holder per `flock`; the bootstrap is only written with the lock; the old socket is only removed once the lock is transferred (`agent-host/bootstrap.ts::prepareSocket`). Assumed: the bootstrap is never emptied after a successful launch, so Ended is always distinguishable from Absent.
- **Persistence and restart**: everything survives (disk). `adopt_all` ends the hosts of finished tasks (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`) and adopts the rest.
- **Concurrency**: the `flock` is the barrier. `Claimed::drop` does an explicit `unlock` because a child forked by another thread could hold a copy of the descriptor (`crates/agent-runtime/src/owned_host.rs::drop`).

### M-PROV-2 · Persistent host: session life inside the host process

```toml state-machine
id = "M-PROV-2"
code = ["agent-host/persistent-core.ts"]
truth = ["memory"]
```

- **Kind**: composite, implicit, in memory. **Defined in**: `agent-host/persistent-core.ts::PersistentHost`.
- **Source of truth**: in-memory fields `session?`, `unavailable`, `stopping`, `stopPromise`, `sessionEnd`, plus `journal.recovering` (derived from disk on open, `agent-host/journal.ts::constructor`).
- **States**:

| State | Encoding |
|---|---|
| No session | `session === undefined`, `!unavailable`, `!stopping` |
| Recovering | `journal.recovering` (the outbox already had commands or an ACK, or `uncertain` exists): every new order is rejected with `host_reconciliation_required` (`close`). It is `readonly` and never exits |
| With session | `session` set (by `start`, by `offer` if `journal_base` is set, or by a control if `opens_on_control`, `agent-host/journal.ts`, `agent-host/journal.ts`) |
| Unavailable | `unavailable = true`: storage failure (`storageUncertain`, `agent-host/journal.ts`) or session ended with `endsWithSession`/`endsWithFailedSession` (`agent-host/journal.ts`) |
| Waiting for final ACK | `sessionEnd` set: the session finished and the ACK of the last cursor is awaited, with 5 s/6 s deadlines (1 s/2 s if it failed) (`agent-host/journal.ts`) |
| Stopping | `stopping = true`, shared `stopPromise` (`agent-host/journal.ts`) |

- **Transitions**: No session to With session (first valid order). With session to Waiting for final ACK to Stopping (native end: Claude's host and Codex's both end with their session, `endsWithSession`; another host only when the session failed, `endsWithFailedSession`). Any to Stopping (`SIGTERM`, `SIGINT`, `stop()`). Any to Unavailable (journal I/O).
- **Rejected**: `start` with a session already open, with another `cwd`, or with `journal_base` set (`agent-host/journal.ts`) throws an **untyped exception**, which becomes `sdk_action_uncertain` and a destroyed socket (`agent-host/journal.ts`, `apply`). `offer`/`interrupt`/`close` without a session behave the same (`agent-host/journal.ts`, `agent-host/journal.ts`, `agent-host/journal.ts`). Orchestrator: any action except `start`/`interrupt`/`close`/`report` gets `rejected single_turn` (`compact`).
- **Terminals**: Stopping (the process exits). Unavailable has no exit: it blocks effects until stop.
- **Persistence and restart**: a host restarted over the same outbox stays in Recovering forever. In practice every new host gets another folder, so this does not happen.
- **Concurrency**: one JS thread. Orders are serialized in the `operations` promise (`settle`); ACKs and `attach` are not (processed on arrival).
- **What it tells its owner**: a host that announces `host_state` journals its state (`reportState`: whether a turn runs, how far its native process got, the inputs it holds and was handed, its open decisions, whether it is idle) right after it grants an `attach`, and on the `report` action, in any state that takes orders; with no session it reports `unstarted`. The state changes none of the states above.

### M-PROV-3 · Owner lane and generation

```toml state-machine
id = "M-PROV-3"
code = ["agent-host/persistent-core.ts", "crates/provider-host/src/wire.rs::check_owner"]
truth = ["memory", "sqlite:provider_active_bindings", "sqlite:provider_binding_controls", "sqlite:provider_bindings"]
```

- **Kind**: explicit in the host, mirrored in Rust. **Defined in**: host `agent-host/persistent-core.ts::current` (`current`, `connection`, `receive`, `attach`); Rust `crates/provider-host/src/wire.rs::attach` (`Connection::attach`), `check_owner` (`check_owner`); the generation is reserved in the store (`reserve_owner`, see M-ENGINE-4).
- **Source of truth**: `journal.ownerGeneration` (fsynced `attached` record, `agent-host/journal.ts::apply`) and `this.owner` (live lane). In Rust: `Connection.failed` and `pending_attach.owner_generation`.
- **States per lane**: Connected (hello and challenge sent, fresh `nonce`) to Owner (attach with generation greater than the journal's and a valid HMAC proof) to Revoked (socket closed, or another lane with a higher generation, `settle`). In Rust: Healthy to Failed (`failed = true` after any error in `submit`, `reconcile` or `next`; sticky, `crates/provider-host/src/wire.rs::attach`), and Healthy to Unwritable (`unwritable = true` after an `acknowledge` that could not be written, as to a host that ended; sticky): an unwritable connection sends nothing more (`check_writer` refuses `submit`, `reconcile` and `acknowledge`) but still reads what the host wrote before, until its end or a read error makes it Failed.
- **Guards**: `current(lane)` before each effect and after each `await` (`Connection`); the ACK requires the generation, `cursor <= sentCursor` and `cursor >= acknowledged` (`attach`). In Rust every operation goes through `check_owner`: a failed connection prepares and sends nothing (`crates/provider-host/src/wire.rs::reconcile_inner`).
- **Rejected**: attach with an equal or lower generation, spent nonce or false proof destroys the socket with diagnostic `owner_message_rejected`. Any frame other than `attach` before becoming owner does the same.
- **Terminals**: Revoked. A reconnection needs a new generation (`PERSISTENCE.md`, paragraph 3).
- **Persistence and restart**: on daemon restart the host keeps running; the new daemon reserves a new generation and attaches.

### M-PROV-4 · Order and its receipt in the host journal

```toml state-machine
id = "M-PROV-4"
code = ["agent-host/journal.ts", "agent-host/persistent-core.ts", "crates/agent-protocol/src/correlation.rs::CommandRegistry", "crates/agent-protocol/src/schema.rs::ReceiptPhase"]
truth = ["memory", "sqlite:provider_commands", "sqlite:provider_control_commands"]
```

- **Kind**: explicit. **Defined in**: `agent-host/journal.ts::settle` (`validateRecord`, `apply`, `settle`); `agent-host/persistent-core.ts::command` (`command`), `receipt` (`receipt`), `flush` (`flush`). Rust mirror: `crates/agent-protocol/src/correlation.rs` (`CommandRegistry`), `crates/provider-host/src/wire.rs::reconcile_inner` (`submit_inner`, `reconcile_inner`), and in the store the `lifecycle_dispatches` rows (M-STORE-4) and `lifecycle_controls` (M-PROV-6).
- **States per `command_id`**:

| State | Where |
|---|---|
| Unknown | in neither `commands` nor `settled` |
| Admitted | `command` record plus `accepted/admitted` receipt, fsynced before the effect (`attach`) |
| Offered / Applied | receipt `accepted/offered` (inputs) or `accepted/applied` (controls) |
| Rejected | `rejected` receipt with a `code` |
| Settled (in memory) | final plus a later frame from the owner: leaves the journal, keeps `digest` and receipt in `settled` (`agent-host/journal.ts::settle`) |

- **Allowed transitions** (`agent-host/journal.ts::validateRecord`): Admitted to Offered/Applied; Admitted to Rejected; phases only move forward.
- **Rejected**: Rejected to anything else (`"Rejected receipt is terminal"`), Offered/Applied to Rejected (`"Possible handoff cannot become rejected"`), phase going back; all by typed error.
- **Admitted forever**: if the effect throws something that is not `InputNotOffered` or `ControlNotApplied/native_code_cells_active`, the host writes no final receipt, destroys the socket and leaves the order Admitted (`agent-host/journal.ts`, `settle`). Resending the same bytes returns that admitted receipt, which Rust reads as `Uncertain` (`crates/provider-host/src/wire.rs::reconcile_inner`), never as permission to retry.
- **Rejections before registering**: capacity (256 orders) or an expired deadline (`awake.passed`) throw before `persist` (`attach`): no trace is left and the socket is destroyed (F-PROV-2).
- **Awake clock since #541** (at `68770a298`, `agent-host/awake-clock.ts::awakeMs`): `awake.passed` measures a deadline in time the Mac was awake. A sleep is the wall clock running ahead of the awake clock by at least 1 s between two looks; the awake clock is now the time the busiest CPU counted (`awakeMs`: for each CPU `user + nice + sys + idle + irq`, the largest one), which stops while the Mac sleeps. Before, it was `process.hrtime`, which on macOS goes on through a sleep: an order written before a sleep was refused at wake by the rejection above, and the owner failed with "Disconnected". Assumed, not checked here: that every CPU's counters advance with wall time while the Mac is awake (if one lagged, the clock would see a false sleep, which only makes a deadline more lenient).
- **Idempotency**: same `command_id` and same digest returns the retained receipt; a different digest is a conflict and the socket is destroyed (`agent-host/awake-clock.ts`). Rust never chains orders: `submit` waits for the final receipt before returning (`crates/provider-host/src/wire.rs::submit_inner`), so the assumption in `settle()` ("the owner sends nothing after an order before saving its result") holds while there is a single owner.
- **Persistence and restart**: the host stays alive, so `commands`/`settled` remain. When the daemon restarts, it reconciles `claimed` rows by resending exact bytes (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`). For an ended host, its outbox is read as `EndedJournal` (`provider-codex/src/ended.rs`, same in Claude) and yields `Offered/Refused/AdmittedOnly/Absent`.

### M-PROV-5 · Event outbox, cursor and ACK

```toml state-machine
id = "M-PROV-5"
code = ["agent-host/journal.ts", "crates/provider-host/src/wire.rs::LaneCursor", "crates/store/src/lib.rs::accept_observation"]
truth = ["memory"]
```

- **Kind**: explicit, composite with M-STORE-5. **Defined in**: host `agent-host/journal.ts::constructor`, `apply`, `compact`; `agent-host/persistent-core.ts::observe` (`observe`), `flush` (`flush`); Rust `crates/provider-host/src/wire.rs::next_inner` (`next_inner`, `acknowledge`), `LaneCursor` (`LaneCursor`); store `crates/store/src/lib.rs::accept_observation` (`accept_observation`).
- **Source of truth**: the host outbox (events with `cursor` = previous + 1, starting at `journal_base` in a continued host) and, in SQLite, `provider_observation_heads` plus the normalization checkpoint.
- **States per event**: Persisted, then Sent to the lane (`lane.sentCursor`), then Delivered to Rust (`LaneCursor.delivered`), then Committed in SQL (observation, checkpoint and facts in one transaction), then ACK sent, then ACK persisted in the host (the event leaves memory; the file on compaction).
- **Guards**: the first event of a new lane must have `cursor <= committed+1` and the following ones must be contiguous (`crates/provider-host/src/wire.rs::readable`). The store accepts only head+1 and treats an already stored cursor with the same digest as `Duplicate` (no facts) and with another digest as `ObservationConflict`. The ACK can only cover what was delivered (`crates/provider-host/src/wire.rs::next_inner`).
- **An ACK that cannot be written** (the host ended after writing its last events): the event stays Committed without its ACK, and the worker no longer holds it (`HostWorker::acknowledge` lets it go once the commit is validated, before the write). The connection becomes Unwritable (M-PROV-3) and the events still in the socket are read and committed; the host that ended keeps them un-ACKed in its outbox, so a later reader of that journal finds them as duplicates and repeats no facts.
- **Redelivery after reconnection**: the host resends from `journal.acknowledged` (`attach`); what Rust already committed arrives as a duplicate and repeats no facts. There are no gaps and no undetected duplicates.
- **Invariants**: capacity is 64 MiB of un-ACKed evidence; beyond that the host marks `uncertain` and stops admitting effects (`agent-host/journal.ts::append`, `agent-host/persistent-core.ts::persist`).
- **A write that fails** (a full disk): its bytes may have reached the outbox, whole or in part, while the host never counted the event. From then on the journal takes no record (`Journal.broken`), so no later event carries that cursor again. An outbox a host of 0.3.71 or before left with a cursor written twice or skipped is read up to the break, the rest as uncertain (`EndedJournal::read`, in the Claude, Codex and Antigravity adapters): the takeover keeps what came before and starts a host that resumes the same session. Before, it refused the whole journal with `InvalidObservation`: on 27 November two nodes the disk paused never got a host again, through a restart, the end of their pause and «Try again».
- **Ordering between receipts and events**: on each turn `flush` sends receipts first and then events (`flush`). Rust queues events that arrive while waiting for a receipt (`crates/provider-host/src/wire.rs::submit_inner`) and ignores stray receipts in `next` (`next`). Read end to end: no consumer depends on receipt/event order.

### M-PROV-6 · Permission decision

```toml state-machine
id = "M-PROV-6"
code = ["agent-host/session.ts", "crates/store/src/controls.rs::put_decision_request", "crates/store/src/controls.rs::claim_control", "crates/store/src/controls.rs::record_control_receipt", "crates/engine-ports/src/journal/records.rs::RuleState"]
truth = ["sqlite:lifecycle_decision_requests", "sqlite:lifecycle_controls", "sqlite:allowed_rules", "sqlite:task_permission_grants"]
```

- **Kind**: composite (host, normalizer, store, domain). **Defined in**:
  - Claude host `agent-host/session.ts::PermissionCallbacks` (`PermissionCallbacks`); Codex host `codex-session.ts` (`asked`, `answered`, plans);
  - Claude normalizer `crates/provider-claude/src/normalizer.rs::fold` (`Checkpoint.asked`) and Codex `crates/provider-codex/src/normalizer.rs::normalize`;
  - store `crates/store/src/controls.rs::put_decision_request` (`put_decision_request`, `stage_response`), `claim_control` (`claim_control`), `record_control_receipt` (`record_control_receipt`), `unresolved_controls` (`unresolved_controls`);
  - domain: run callbacks, emptied when the host ends (`crates/domain/src/lifecycle/observations.rs::runtime_fact`).
- **Source of truth**: the pending promise inside the host (the only thing that can unblock Claude). **Copies and derivatives**: event `decision_requested` in the outbox; `asked` in the checkpoint; row `lifecycle_decision_requests` (epoch = event cursor); domain callback and card; row `lifecycle_controls` of the answer.
- **States in the host**: Asking (no epoch), then Pending (epoch = persisted cursor), then Settled `answered | cancelled` (event `decision_settled`). With no persistable epoch the request is denied at once (`agent-host/session.ts::PermissionCallbacks`).
- **States of the answer** (`lifecycle_controls`, trigger `crates/store/src/controls.sql`): `prepared -> claimed -> handed | rejected | uncertain`; `prepared -> revoked` (if the callback is no longer `Answered`, `crates/store/src/controls.rs::still_wanted`).
- **Terminals**: `uncertain` is terminal in the table.
- **Double-answer guards**: one row per callback (`control_id` = callback, `crates/store/src/controls.rs::stage_response`). In the host, `respond` requires the same `request_id`, `epoch`, `kind`, `tool_use_id` and an identical `asked` (`agent-host/session.ts::entry`); the second answer finds the entry deleted and gets `rejected stale_request`. Checked: a decision cannot be applied twice.
- **Persistence and restart**: if the host dies, the domain empties the callbacks when it records `HostEnded`; a resumed Claude does not keep the question (see F-PROV-3 for what remains in the checkpoint). An `uncertain` answer is never reconciled (H-PROV-1).
- **Response since phase 3 of the provider adapters work**: each request carries the response its adapter declares (`Observation::Asked.response`, `DecisionResponse`: `live | message | not_resumable`; every adapter's `decision_response`, in its `normalizer.rs`). Before a relaunch records `HostEnded`, the owner stages `RuntimeObservation::QuestionsOutliveHost` when the adapter answers questions by message (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`): the open single questions are kept (`QuestionKept`, the same record a move uses), the resumed session waits for their answer, which is its next input. Live and not-resumable requests are emptied with the host as before. A turn end whose disposition is `broken` aborts the execution's open decisions (`store-sqlite/src/owner.rs`, `RecordDecisionAborted`).

### M-PROV-7 · Native session inside the host

```toml state-machine
id = "M-PROV-7"
code = ["agent-host/session.ts", "agent-host/codex-session.ts", "agent-host/antigravity-session.ts"]
truth = ["memory", "file:native-sessions", "sqlite:provider_conversation_metadata", "sqlite:provider_conversations"]
```

- **Kind**: explicit in code, in memory.
- **Claude** (`agent-host/session.ts::close`): `turnOpen`, set `inputs` (sends waiting for echo, max 64), `closing`, `seenResult`, `child`/`childEnded`. States: Opening (no `init`), Idle, Turn open (offer or root `assistant`), Idle (root `result`), Closing (`close()`), Finished (`finished` waits for the real exit of the native process, `consume`). `forceStop` = `close` + TERM + KILL with 2 s between steps (`forceStop`). Orchestrator: closes input after the first `result` with no pending sends (`consume`).
- **Codex** (`agent-host/codex-session.ts::result`): `opening` (`initialize -> account -> thread_resume | thread_start`), `thread`, `turn`, `queue` (max 64), `starting`, `pumping`, `closed`/`closing`, `asked`/`answered` (plans), child states. Opening deadline is 90 s (`OPENING_TIMEOUT_MS`, `CodexSession`). A queued input starts only with no open turn (`pump`, `input`); one offered while a turn runs or starts is confirmed at once with `alondra/inputQueued` (`offer`).
- **Antigravity** (`agent-host/antigravity-session.ts::child`): `opening` (`initialize -> authenticate` (when the access does not sign in by itself) `-> session_resume | session_new -> configure`, bounded by 90 s; a timeout names the step it stopped at), `turn` (one `session/prompt` at a time), `queue` (max 64, a prompt over 900 000 bytes refused), `asked` (requests agy waits on, max 64), `answered`, `closing`/`closed`, child states. An input offered during a prompt is confirmed at once with `alondra/inputQueued` and sent when agy answers the prompt (`pump`). Each turn ends with `promptEnded` (with agy's `stopReason`, or `null`) or `promptFailed`; either one settles what agy still asks `cancelled`, clears `answered` and starts the next queued input (`endTurn`). `answered` keeps the answers of the open turn only, so a request agy repeats gets the same answer, and past 256 the oldest is dropped instead of failing the session. A permission request too large for a card is refused at once with `reject_once` and reported as the `decision_too_large` failure, and the session goes on. A request for one of Alondra's own tools (`mcp_alondra_`) is allowed once in every mode but plan. `forceStop` cancels the turn, then `close`: `session/close` with 500 ms of grace, SIGTERM to agy and SIGKILL a second later; once the session ends, the host ends its own process group (`antigravity-main.ts`, `process.kill(0, 'SIGKILL')`), which agy and whatever it started share.
- **Source of truth**: the native process; the host only carries a technical mirror.
- **Persistence and restart**: nothing of the Claude or Codex host survives a host restart (the session resumes through `resume`/`thread_resume`). The Antigravity host keeps, beside its state folder, `native-sessions/<conversation>` (a `0600` file in a `0700` folder: agy's session id, the account, the access and agy's version), written when the session opens, or, for a new session that still owes the node its instructions (when agy cannot append them to its system prompt) or a handoff, once the prompt that carries them is sent; a later host of the node with the same account and access reads it to `session/resume` that session, and a file that is not private refuses the session instead of being replaced.
  An Antigravity host taken again after its host died (`sdk_owner::take_host_into`) or adopted by a new daemon
  (`sdk_owner::launch_admitted`) receives the task's handoff (`provider_transition::forgotten_session_handoff`, built
  from the task's records like a change of provider's); the host puts it after the node's instructions and before the
  next input only when `agy` refuses to resume the session (`agent-host/antigravity-session.ts`). A handoff the records
  cannot make leaves the host without one. Whether a provider's host does this is its adapter's
  `hands_off_a_forgotten_session`.

### M-PROV-8 · Life of each input

```toml state-machine
id = "M-PROV-8"
code = ["agent-host/persistent-core.ts", "crates/provider-host/src/wire.rs::submit_inner", "crates/provider-contract/src/lib.rs::Handoff"]
truth = ["derived", "sqlite:lifecycle_inputs", "sqlite:provider_input_metadata"]
```

- **Kind**: composite (host, dispatch, normalizer, domain). **Defined in**: host `agent-host/persistent-core.ts::command` (`start`/`offer`), `agent-host/session.ts::offer`, `agent-host/codex-session.ts::offer`; Rust `crates/provider-host/src/wire.rs::attach`; dispatch M-STORE-4; normalizers (`taken`/`finished` in Claude, `input_starts`/`accepted` in Codex).
- **States (observable)**:

| State | Evidence |
|---|---|
| Prepared | row `prepared`, bytes not yet recorded |
| Claimed | row `claimed` plus exact bytes (`record_command`) |
| Rejected before offer | receipt `rejected` or capability not announced: `Handoff::RefusedBeforeOffer` |
| Offered | receipt `offered`: Claude put it in the SDK `Input` queue; Codex in its `queue` (for a worker with an open thread, **only queued**, `agent-host/codex-session.ts::offer`) |
| Uncertain | `submit` failed after it could have written: `Handoff::Uncertain` (`crates/engine-sdk/src/sdk_owner.rs::submit`; `submit` at `3fc0370ea`). Since #505 an external stop of the owner no longer produces it: `Owner::end` waits for the handoff's receipt before the host is asked to end (`host`, M-ENGINE-5) |
| Starting (Codex) | event `alondra/inputStarting` (`input_starts`) |
| Held | `Input { stage: Accepted }`: Claude `command_lifecycle queued`; Codex `inputQueued` for an input offered during a turn, else `inputAccepted`; Antigravity `inputQueued` during a prompt, else `promptSent` |
| Taken | `TurnStarted`/`Input { stage: Started }` |
| Dropped | `Input { stage: Discarded }` (Codex `turn/completed` without the message; Claude `result` that names it without taking it) or `Input { stage: Refused }` (Codex `inputRefused nativeSubmitted:false`, `inputRejected`; Antigravity `inputRefused`) |

- **Double delivery**: the Claude host rejects a repeated `input_id` while it is pending (`agent-host/session.ts::offer`); a resend from the domain uses a new `input_id` (`HandoffResent`). Across different hosts (continuation) the pending set starts empty: what prevents double delivery is the domain's decision on a doubtful handoff (card `resend_doubtful`), not the host.
- **Zero delivery**: "Offered" does not prove the native process received it (in-memory queue of the host). If the host dies first, the ended journal says `Offered` and the domain decides on recording `HostEnded` (`resume`). Since phase 3 of the provider adapters work the provider confirms each input's stage (`accepted | started | discarded | refused`), and an input it never accepted never counts as sent; an input a host only queued is accepted, and a host that dies before starting it leaves it to the same `HostEnded` decision.

### M-PROV-9 · Claude normalizer checkpoint

```toml state-machine
id = "M-PROV-9"
code = ["crates/provider-claude/src/normalizer.rs::Checkpoint", "crates/provider-claude/src/normalizer.rs::normalize"]
truth = ["sqlite:provider_normalization_checkpoints"]
```

- **Kind**: explicit, per run. **Defined in**: `crates/provider-claude/src/normalizer.rs::Checkpoint` (`Checkpoint`), `normalize` (`normalize`).
- **Source of truth**: `provider_normalization_checkpoints` (one row per run, cursor = the observation's). It is rebuilt observation by observation; there is no cache.
- **State**: `turn` (`LogicalTurn`), `work`, `woken`, `taken`, `finished`, `asked`, `isolated`, `pr_commands`, `pr_close_commands`, `mcp_calls`, `listed`, `running`, `limit_resets_at`, `seen_tasks`, `initialized`.
- **Special transitions**: first cursor of a continued host: `forget_ended_host` clears `turn`, `work`, `woken`, `taken`, `finished`, `listed`, `running` (`forget_ended_host`, `normalize`), but **not** `asked`, `isolated`, `pr_commands`, `pr_close_commands`, `mcp_calls`, `limit_resets_at` (F-PROV-3). Last events of an ended host (`host_ended`): native exit and iterator end produce no facts (`normalize`).
- **Rejected**: an `Unsupported`/`InvalidObservation` error from the fold restores the previous checkpoint. The observation then yields no facts, unless it was the SDK `Result` event: that one yields `UnreadTurnEnd` (`normalize`, `normalize`), which the lifecycle records as evidence it could not apply (`EvidenceUnapplied`, or a `Contradicted` record while a turn is open; `crates/agent-application/src/lib.rs::domain_fact`). An error of another kind propagates and the owner discards the observation with a reason (`crates/engine-sdk/src/sdk_owner.rs::claim_record_and_offer_without_receipt`); the discard also records `RecordUnappliedEvidence` on the task's lifecycle (M-STORE-5).
- **Invariants**: accepting facts from another run is impossible by construction. The event must match task, node, conversation, instance, generation, host and fence (`Driver`), the store requires the run to be the current one (`crates/agent-application/src/lib.rs`), and the previous checkpoint must be at `cursor-1`.
- **Since #537 and #540** (at `68770a298`): `pr_commands` is gone. An older checkpoint's set is read into `_pr_create_commands` and never written again (`crates/provider-claude/src/normalizer.rs::Checkpoint`), so a `gh pr create` result emits nothing; only a successful `gh pr close` still yields `PullRequestsChanged` (`note_pr_commands`, `pull_request_facts`, `note_pr_commands`). `LogicalTurn` keeps `error_detail` and `error_said` next to `error` (`LogicalTurn`); a root assistant message without `error` after one with it clears all three and emits `ModelAnswered` if not yet emitted (`fold`), so the turn ends `Completed` instead of `ApiFailed` (M-ENGINE-28). Turns that end at a new `init` or at `idle` build their failure the same way (`api_failure`, `api_failure`).

### M-PROV-10 · Codex normalizer checkpoint

```toml state-machine
id = "M-PROV-10"
code = ["crates/provider-codex/src/normalizer.rs"]
truth = ["sqlite:provider_normalization_checkpoints"]
```

- **Kind**: explicit, per run. **Defined in**: `crates/provider-codex/src/normalizer.rs::Checkpoint`, `skip`.
- **State**: `thread`, `process`, `turn`, `idled`, `work`, `asked`, `accepted`, `accepted_plans`, `queued`, `input_starts`, `continuation(s)`, `child_*`, `model*`, `blocked_policy`.
- **Since phase 3 of the provider adapters work**: `queued` holds the inputs the host confirmed queued during a turn (`Input { stage: Accepted }` once); `inputAccepted` of a queued input names nothing again; a thread idle while a turn started for an accepted input is still open, or while an input is queued, is reconciled only after that turn ends (`fold`, `end_turn`). The first cursor of a continued host and a new `processGeneration` clear `queued`.
- **Special transitions**: first cursor of a continued host clears turn, work, starts and children (`normalize`); `alondra/threadReady` with another `processGeneration` also clears `asked`, `accepted` and `accepted_plans` (`normalize`).
- **Rejected**: fold errors propagate and the owner discards the observation with a record (`discarded_observations`) and a `RecordUnappliedEvidence` on the task's lifecycle (M-STORE-5). A `turn/completed` whose status is none of `completed`, `interrupted` or `failed` is not an error: it yields `UnreadTurnEnd` and the turn stays open (`fold`).
- **Invariants**: facts from another run are refused as in M-PROV-9; it also ignores events of a thread that is not the root (`fold`, `normalize`).

### M-PROV-11 · Codex host process and native life

```toml state-machine
id = "M-PROV-11"
code = ["agent-host/codex-main.ts", "agent-host/persistent-core.ts"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `agent-host/README.md` ("Codex process supervision"), `agent-host/codex-main.ts::host` (`endsWithSession`, `endHostGroup`), `agent-host/persistent-core.ts::open`; Rust `CodexWorker::native_liveness()` (`NotStarted | Alive(Member) | Lost`).
- **States**: No app-server (opens on first input), Alive, Lost. The host ends when its native session ends, waits for the ACK of the last cursor (5 s without progress, 6 s watchdog) and kills its group with the lock still held.
- **Overlap**: the Codex recovery work (phase 2), points 9-11 ("not started yet" versus "lost it", typed exit, adopted host pid).

### M-PROV-12 · State of each account

```toml state-machine
id = "M-PROV-12"
code = ["crates/core/src/accounts.rs::AccountState", "crates/core/src/accounts.rs::AccountsConfig", "crates/daemon-engine/src/accounts.rs::check_current", "crates/domain-model/src/account_login.rs::AccountLoginPhase"]
truth = ["file:options.toml", "sqlite:account_configuration", "sqlite:account_distribution", "sqlite:account_logins", "sqlite:account_model_catalogs", "sqlite:accounts", "sqlite:model_profiles", "sqlite:task_accounts", "sqlite:settings_projection_receipts"]
states = "crates/core/src/accounts.rs::AccountState"
variants = ["Unchecked", "SignedIn", "SignedOut", "Unavailable", "Disabled", "PolicyRefused"]
```

- **Kind**: derived, snapshot. **Defined in**: `crates/core/src/accounts.rs::changed` (`AccountState`: `Unchecked | SignedIn | SignedOut | Unavailable | Disabled | PolicyRefused`), `changed` (`AccountsConfig::changed`); produced in `crates/daemon-engine/src/accounts.rs::observe` (Claude), `check_current` (`check_current`, Codex) and `probe_current_codex`.
- **Source of truth**: `options.toml` (`enabled`, order, policy) plus the native probe. The domain stores the snapshot (`RecordAccounts`) and each probe replaces it whole.
- **Transitions**: `PolicyRefused` is entered by `RecordAccountPolicyRefused` (a provider refusing the account's native policy before any work) and by an Antigravity turn that ended without Alondra's tools (`AntigravityStatus::tools_blocked`, M-LIFE-25), from `SignedIn`/`Unchecked`; `SignedOut` is also entered when Google refuses an Antigravity account's own key during a turn (`AntigravityStatus::key_refused`), and no probe leaves it: only another key, the user's «I signed in» or a turn the model answers does; `record_accounts` (`claude_access.rs`) keeps it while a probe reports `SignedIn`/`Unchecked` with the same identity and billing, and any other fact (another identity or billing, signed out, unavailable, turned off then on again) closes it; no timer does. Otherwise any state to any other on each probe; `Disabled` if `enabled=false`; `Unavailable` if the probe fails (`refused_alone`, `record_accounts`); `Unchecked` at startup or on re-enable (`claude_access.rs`).
- **Concurrency (fence)**: the probe commit compares `accounts`, configuration versions and `options.toml` with the snapshot taken before (`commit_probe`, `hold_on_claude`); if they changed, `stale_probe` and it is repeated. It does not include usage (`account_usage`), on purpose: readings are ordered by measurement time in `record` (F-PROV-1, fixed).
- **Selection over these states** (`select_for_node_with_tools`, `crates/daemon-engine/src/accounts.rs`): the distribution counts a `SignedOut` account that keeps its work (`keeps_work_signed_out`, `crates/core/src/usage.rs`: subscription billing and a last usage reading with neither the session nor the week used up; never measured or used up, it holds nothing). When the account the distribution chooses, or the preferred one (the account of the task's conversation, or of the orchestrator's), is `SignedOut`, the choice refuses with `account_signed_out` and the work waits on it, with no card and no move to another account or provider. When the chosen account was signed in again (`sign_ins > 0`) and its model catalog is not read yet (`record_accounts` clears it on that transition), the choice refuses with `account_check_in_progress` and nudges the account check, which reads accounts and catalogs together; the work starts there once the catalog is recorded. Both codes are waits in admission, auto launch and a change of role (`WAITS_FOR_ACCOUNT`), and an orchestrator tool refused with `account_signed_out` is settled with no effect (`TOOL_REFUSALS`); no timer ends them, the next probe or Claude answer does.
- **Missing**: outside Antigravity, no native error of a node (401, "login expired") changes the state; that is the scope of the expired provider login work.

### M-PROV-13 · Usage and limit of each account

```toml state-machine
id = "M-PROV-13"
code = ["crates/core/src/usage.rs::AccountUsage", "crates/core/src/usage.rs::record", "crates/daemon-engine/src/usage_probe.rs::measure_account", "crates/core/src/usage.rs::UsageState"]
truth = ["derived", "sqlite:account_usage"]
```

- **Kind**: implicit, derived from readings. **Defined in**: `crates/core/src/usage.rs::exhausted_until` (`AccountUsage`, `ran_out`, `exhausted_until`), `record` (`record`); `crates/domain-rules/src/rules/account_rules.rs` (`RecordAccountUsage`).
- **States per window**: Unmeasured, then With margin (`used < FULL`, not `exhausted`), then Exhausted until `resets_at` (`exhausted` or `used == FULL`, with a future reset), then Exhausted with no known time, then With margin again (`resets_at` passes, another reading arrives, or in Codex a working turn, `native_turn_worked`).
- **Writers**: `usage_probe::measure_account` (full reading, always `exhausted:false`, `crates/daemon-engine/src/usage_probe.rs::reading`), `usage_probe::record_limit` (orchestrator), turn observations (`crates/store-sqlite/src/owner.rs::stage_observation_with_identity`, `stage_observation_with_identity`; a turn that failed for usage holds a Codex account, and an Antigravity one only when its access reads usage with `agy -p /usage`, as a session window until its reset or that account's next reading; a key billed per use is never held, its limits being per minute), `accounts::check_current` (Codex), and `antigravity_accounts::observe` (Antigravity, from `check_current`): a Google or
  Enterprise account's `agy -p /usage` reading after its check, and again in the account round when a node ended a turn
  on it since its last reading. That second reading is decided by a map in memory (`antigravity_accounts::ACTIVITY`),
  per Alondra home and account, of its last finished turn (`turn_ended`, from `wiring::feed` on `alondra/promptEnded` or
  `alondra/promptFailed`) and its last reading; the reading is noted before it runs, so one turn leads to one reading at most. Nothing of
  it survives a restart, and the rounds right after startup read nothing. Codex's account check reads `account/rateLimits/read` through `ProbeReport::usage_reading` (`crates/core/src/codex_account.rs`): with `ordinaryUsageAllowed: true` it records the percentages; with `false` it records them too, plus the exhausted native-limit mark, so the account shows its current reading and stays held until a later check says `true`; with `null` (the provider does not know) it records nothing and the last reading stands. No reset time ends that hold: only Codex's answer does.
- **Invariants**: enforced in `record`: an older reading does not overwrite a newer one. A window measured after the reading's `at` stays, and a complete reading removes only windows measured before it (F-PROV-1, fixed). Readings an ended host's journal commits on adoption still carry the commit time (see F-PROV-1).

### M-PROV-14 · Orchestrator batch over the host

```toml state-machine
id = "M-PROV-14"
code = ["agent-host/persistent-core.ts", "agent-host/session.ts", "agent-host/codex-session.ts"]
truth = ["memory"]
```

- **Kind**: explicit, bounded. **Defined in**: `agent-host/persistent-core.ts::command`, `agent-host/session.ts::permissions`, `consume`; Codex `codex-session.ts` (`if (this.config.orchestrator) this.close()` when the turn ends).
- **States**: one turn per host; any later input is rejected with `single_turn`; after the `result` with no pending sends the input is closed and the host ends. The batch machine itself belongs to ORCH (M-ORCH-1/3).

### Findings

#### F-PROV-1 · A usage reading measured before a limit erases it when it arrives later: the account reads as having margin again
**Status**: FIXED in #613, as the user decided on 2026-11-22 (the latest measurement wins, by measurement time).
`usage::record` leaves a window measured after the reading's `at` as it is, and a complete reading no longer removes
a window measured after it. Test: `usage::margin_tests::a_probe_measured_before_a_limit_and_recorded_after_it_leaves_the_limit_standing`,
failing on `e1d5ec2aa` and passing with the fix. The variant of an ended host's journal (readings committed on
adoption with `at = now`) is **not** fixed: the observation carries no event time (`OrderedObservation` has none),
so ordering it needs the host to stamp its events, which is the provider adapters' work. The user decided on
2026-11-24 to refer it there; it is listed in "Referred to the tasks that own them".
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low to medium (each account is probed every 15 min, `crates/daemon-engine/src/usage_probe.rs::EVERY`; a probe takes seconds and up to 60 s, `TIMEOUT`; a limit arriving inside that window is enough) · **Overlap**: no open task. Issues #396/#330/#342 are about how limits are shown, not their order. `git log` of `usage.rs` and `usage_probe.rs`: no later fixes. The evidence is new.
- **Invalid state/transition and broken invariant**: M-PROV-13 in "With margin" after the account itself said "Exhausted", because `RecordAccountUsage` applies readings in arrival order, not measurement order. This breaks the assumed invariant "an older reading does not overwrite a newer one".
- **Evidence**:
  1. `measure_account` takes `measured_at` before launching the probe (`crates/daemon-engine/src/usage_probe.rs::measure_account`) and the reading is always `complete: true` with `exhausted: false` (`reading`).
  2. Meanwhile a node of that account receives `rate_limit_event` with `status: rejected`: the normalizer produces a window `exhausted: true` (`crates/provider-claude/src/normalizer.rs::rate_limit_window`) which the store records with `at = now` (`crates/store-sqlite/src/owner.rs::stage_observation_with_identity`). In the orchestrator, `record_limit` does the same with `used: FULL, exhausted: true` (`crates/engine-orchestrator/src/orchestrator_provider.rs::record_limit`).
  3. The probe finishes and publishes with `at = measured_at` (`crates/daemon-engine/src/usage_probe.rs::measure_account`). The `commit_probe` fence compares accounts, versions and `options.toml`, not `account_usage` (`crates/daemon-engine/src/accounts.rs::commit_probe`), so the commit passes.
  4. `record` replaces the window of the same dimension without looking at `measured_at` (`crates/core/src/usage.rs::measured_at`); it only protects the native-limit mark of Codex (`record`). `RecordAccountUsage` applies it as is (`crates/domain-rules/src/rules.rs::apply`).
  5. `plan_exhausted`/`plan_exhausted_until` no longer see the exhausted window (`crates/core/src/usage.rs::plan_exhausted`).
- **Minimal sequence**:
  1. The probe of account A starts at t0.
  2. At t1 > t0 a turn of A is rejected by a limit and the Session window is recorded as exhausted until R.
  3. At t2 the probe publishes Session `used = 0.97`, `exhausted:false`, measured at t0.
  4. A reads as having margin until the next rejection or the next probe (15 min).
  - Variant with the same origin: events of an ended host are committed on adoption, maybe hours later (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`), and their usage readings are recorded with `at = now` (`crates/store-sqlite/src/owner.rs::stage_observation_with_identity`): an old reading from the journal overwrites a recent one.
- **Impact**: `out_of_quota` stops moving the task (`crates/domain-model/src/task_selection.rs::out_of_quota`), selection picks A again for new starts, and `usage_resets_by_task` loses the return time of held tasks that have none of their own (`crates/domain-model/src/provider_access.rs::usage_resets_by_task`). Work starts, hits the limit and waits again; nothing is corrupted.
- **Deterministic test and ablation**: a pure domain test on `DomainState`: `RecordAccountUsage` with Session exhausted at `at = 200`, then a complete `RecordAccountUsage` with Session `used 9700`, `exhausted:false` and `at = 100`; assert `plan_exhausted(150)` is true. Today it fails (returns false). Ablation: remove the `measured_at` comparison in `record`.
- **Expected fix and files**: `record` ignores, window by window, a reading whose `at` is lower than the stored `measured_at` (and the probe fence includes the `account_usage` revision of that account); readings from an ended journal carry the event time, not the commit time. Files: `crates/core/src/usage.rs`, `crates/daemon-engine/src/usage_probe.rs`, `crates/store-sqlite/src/owner.rs`.

#### F-PROV-2 · The reconciliation resend of an order the host never had, past its deadline, is rejected by destroying the socket: adoption fails and a live host is taken for lost
**Class**: CONFIRMED (path read end to end) · **Severity**: S2 · **Probability**: low. It needs a `claimed` row with recorded bytes that the host did not admit (the daemon dies between the commit of `record_command`/`record_control` and the socket write) and an adoption more than `io_timeout` (120 s awake) after the order was prepared (daemon stopped or slow update while the host stays alive, which is by design) · **Overlap**: the Codex recovery work (phase 2), point 8 ("Rejections of a host order come with a typed code (`rejected` plus `code`), not as `sdk_action_uncertain`"). That point is about the rejection of actions; this path (admission rejection before registering, during a reconciliation) is **new** evidence for that task, with its consequence on adoption. #481 already touched the deadline for Mac sleep, not reconciliation.
**Status**: still holds at `68770a298`. #541 changed only how the host measures awake time (M-PROV-4): it removes the
sleep trigger of the same socket-destroying rejection (an order written before a sleep, refused at wake), not this
one. A reconciliation more than `io_timeout` of awake time after the order was prepared is still refused before
`persist` with no receipt, and `take_host_into` still propagates it (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`, `take_host_into` at
`68770a298`).
- **Invalid state/transition and broken invariant**: M-PROV-4, "Unknown" plus resend: the host answers neither `rejected` nor a receipt, it cuts the lane. A reconciliation is by construction later than the order's deadline, and for an order the journal does not have, the right answer is positive: "it was never offered".
- **Evidence**:
  1. `command()` looks for the `command_id` in `commands`/`settled` (`agent-host/persistent-core.ts::command`); if absent, it checks capacity and deadline **before** registering and throws `"Command admission refused"` (`command`).
  2. The order queue catches the exception: `socket.destroy()` plus diagnostic `owner_command_uncertain` (`receive`). No receipt.
  3. Rust, in `reconcile_inner`, waits for a receipt of that order (`crates/provider-host/src/wire.rs::reconcile_inner`) and gets the disconnect: `Err`, `failed = true`.
  4. `take_host_into` propagates the error with `?` (`crates/engine-sdk/src/sdk_owner.rs::take_host_into`); the `end_refused` path only covers a failure of `adopt_owner` (`take_host_into`), not of reconciliation.
  5. `adopt_all` to `not_taken` to `lost` (`crates/engine-sdk/src/sdk_owner.rs::lost`, `adopt_all`, `not_taken`): `end_dead_host_claims` sees pending claims and ends the live host (`end_dead_host_claims`), and `RecordHostLost` raises the lost-host card.
  6. The deadline is in the exact bytes (`deadline_ms = now + io_timeout`, `crates/provider-host/src/adapter.rs::command`), so retrying with the same bytes always fails the same way.
- **Minimal sequence**:
  1. The owner records order C (`claimed` plus bytes).
  2. The daemon dies before writing it.
  3. The host stays alive.
  4. The daemon returns 3 min later.
  5. Adoption reconciles C, the host cuts the socket, the host is declared lost, the running turn is cut with TERM, and a card goes to the user.
- **Impact**: a node that was working fine loses its running turn and the user sees "host lost" where a clean adoption was due; "Retry" relaunches with the resumed session. Nothing is lost permanently.
- **Deterministic test and ablation**: a host test (`agent-host`, no real Claude: the `SessionFactory` double already used by `ownership.test.mjs`/`reconcile.test.mjs`) with an injected `AwakeClock`: attach, send an order with an already passed `deadline_ms` and a new `command_id`, assert a `rejected` receipt with a typed code arrives and the socket stays open. Today the socket closes without a receipt. In Rust, with the `ModelHosts` double, a `take_host_into` case whose reconciliation receives that rejection must resolve the row as `rejected` and adopt. Ablation: throw again before `persist`.
- **Expected fix and files**: the host registers the order and answers `rejected` with `code: expired` (or `capacity`) without effect; Rust reads it as `RefusedBeforeOffer` and the input returns to the queue. Files: `agent-host/persistent-core.ts`, `crates/provider-claude/src/wire.rs` (and its twin in `provider-codex`).

#### F-PROV-3 · The Claude checkpoint carries open decisions and calls over from the host that died; when full, a new decision is silently dropped
**Class**: CONFIRMED (mechanism) · **Severity**: S3 as reached today; S1 if the cap is reached (Claude waits for a permission nobody will see) · **Probability**: very low for the cap (64 dead hosts without an orderly close, each with an open decision, in the same run generation) · **Overlap**: issue #328 ("Log fold errors in the Claude normalizer with cursor and error") covers only logging of the swallowed error. the stalled-node recovery work (phase 3) (`DecisionGone`) looks at the decision from the domain, which is already cleaned. New evidence for both.
**Status**: still holds at `68770a298` for `asked` (`forget_ended_host` `crates/provider-claude/src/normalizer.rs::forget_ended_host`, cap `MAX_ASKED` `MAX_ASKED`, `fold`), `isolated`, `mcp_calls` and `pr_close_commands`. Evidence step 4 changed with #537: the `pr_commands` set and `PullRequestOpened` no longer exist (an older checkpoint's set is read and dropped, `Checkpoint`), so the cap now only drops later `gh pr close` commands (`MAX_PR_COMMANDS`, `MAX_PR_COMMANDS`, `note_pr_commands`), whose loss only skips a fresh read of the task's registered PRs.
- **Invalid state/transition and broken invariant**: M-PROV-9 with entries in `asked` (and in `mcp_calls`, `pr_commands`, `pr_close_commands`, `isolated`) from a Claude process that no longer exists.
- **Evidence**:
  1. `forget_ended_host` clears turn, work and entries, not `asked` nor the call sets (`crates/provider-claude/src/normalizer.rs::forget_ended_host`).
  2. A host that dies without closing (SIGKILL of the group when its lock loses its name, `agent-host/persistent-main.ts::main`; a Mac hang or reboot) emits no `decision_settled`: only `PermissionCallbacks.close()` does, inside an orderly close (`agent-host/session.ts::close`). The domain does empty its callbacks on recording `HostEnded` (`crates/domain/src/lifecycle/observations.rs::runtime_fact`); the checkpoint does not.
  3. `DecisionRequested` requires `asked.len() < 64` and a non-repeated `request_id` (`crates/provider-claude/src/normalizer.rs::fold`); otherwise `InvalidObservation`, which `normalize` swallows by restoring the checkpoint and producing no facts (`normalize`): no `Asked`, no card, and the host keeps waiting for the answer.
  4. For `mcp_calls`/`pr_commands` the cap makes new calls not remembered (`note_mcp_calls`, `note_pr_commands`): `McpToolFailed` and `PullRequestOpened` of later commands are lost.
  5. Contrast: Codex does clear `asked`, `accepted` and `accepted_plans` when the process changes (`crates/provider-codex/src/normalizer.rs::normalize`).
- **Minimal sequence**:
  1. Claude asks for permission (epoch E, `asked = {E}`).
  2. The host dies without an orderly close.
  3. A continued host resumes the session: `forget_ended_host` leaves `asked = {E}`.
  4. Repeat up to 64.
  5. The next request is silently dropped and the turn stays open.
  - Variant (unverified): if the SDK repeated `request_id` across processes, step 5 would happen at the first repetition. Not checked: it would need reading the SDK, outside the permitted scope (`node_modules`).
- **Impact**: see severity; today a stale entry occupies a slot, at the cap a decision is lost and Claude waits forever.
- **Deterministic test and ablation**: a pure normalizer test (in-memory checkpoint like those at `crates/provider-claude/src/normalizer.rs::a_decision_request_is_asked_at_its_cursor_and_settles_once_with_the_turn_it_continues`): `decision_requested` at cursor 3, then `first_cursor = 4`, and assert `asked` is empty after the first event of the new host. Today it stays `{3}`. Ablation: remove the added `clear`.
- **Expected fix and files**: `forget_ended_host` also empties `asked`, `mcp_calls`, `pr_commands`, `pr_close_commands` and `isolated` (the requests and calls died with their Claude), and a reached cap is recorded as a discard with a reason instead of being swallowed (`crates/provider-claude/src/normalizer.rs::normalize`). File: `crates/provider-claude/src/normalizer.rs`.

#### F-PROV-4 · A continued host rejects `start` without a type (known overlap)
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium when there is a continuation with the launch permission pending · **Overlap**: the Codex recovery work (phase 2), point 7, with exactly this evidence. **Not new**; listed so the inventory is complete. It adds no work outside that task.
- **Invalid state/transition and broken invariant**: M-PROV-2, `start` on a host with `journal_base` set is refused with an untyped exception.
- **Evidence**:
  1. `agent-host/persistent-core.ts::command` throws `"Owned session configuration refused"` if `journal_base` is set; it ends as `sdk_action_uncertain` and a destroyed socket (`command`, `receive`).
  2. Rust sends `Action::Start` whenever the operation is `Launch` (`crates/provider-host/src/adapter.rs::prepare`).

### Hypotheses

#### H-PROV-1 · A response to a decision that ends `uncertain` is never reconciled
What is known: `lifecycle_controls` makes `uncertain` terminal (`crates/store/src/controls.sql`); `unresolved_controls` only resends `claimed` rows (`crates/store/src/controls.rs::unresolved_controls`); nothing in the domain or the engine reacts to an `uncertain` control. If the host never applied the answer, Claude keeps waiting for the permission (the promise lives in the host, M-PROV-6) while the domain has the callback `Answered`: an open turn with no exit (S1).

What is missing: a realistic trigger where the host does not apply the answer. Ruled out: lane revocation between registration and effect (there is no event boundary between `persist` and `session.respond`, `agent-host/persistent-core.ts::command`), and sending over an already failed connection (`prepare_control` fails before recording bytes, `crates/provider-host/src/wire.rs::reconcile_inner`, and the row stays in `unrecorded_controls`). Remaining: admission rejection by deadline when the host's `operations` queue is busy for more than `io_timeout` with an order from an earlier lane (for example two `Owner`s over the same host, H-ENGINE-1), or a partial `write`. With a trigger, the test would be a `take_host_into` case with the host double leaving the answer pending and an `uncertain` row.

Overlap: the provider adapters work (phase 3) point 9 (`response: live | message | not_resumable`) and the stalled-node recovery work (phase 2) (`host_state` with open decisions, which would allow detecting the contradiction "the host waits, the domain considers it answered"). Neither names this case.

#### H-PROV-2 · An input "offered" to Codex is only queued in the host
What is known: for a worker with an open thread, `offer` puts the input in `queue` and returns without waiting for `turn/start` (`agent-host/codex-session.ts::offer`), and the host writes the `offered` receipt. If the host dies before `pump`, its journal says `Offered`; in the continued host `first_cursor` empties `input_starts` without producing `InputDropped` (`crates/provider-codex/src/normalizer.rs::normalize`).

What is missing: how the domain resolves that input on `HostEnded` (`resume`, `crates/domain/src/lifecycle/observations.rs::runtime_fact`) when there are two or more such inputs. This is point 10 of the provider adapters work (phase 3); it is not pursued further.

## Daemon devices, pairing, self-update and relay (`SERVER`)

Scope: audited at commit 1567967b9. The devices part covers the daemon-side device lifecycle (approval, direct
pairing, local terminal pairing, relay enrollment, revocation, expiry, iroh, push recipients) and the daemon's
self-update and relaunch. It excludes `operation_journal`, `views/*` and `domain_delivery` apart from push
distribution. The relay part covers `crates/relay` (pairing mailbox, device registry, push and Live Activity
registrations, JWKS cache). Accounts, web sessions, invitations and the waitlist are not in this repository:
Alondra Cloud's own service holds them and tells the relay what it removed through the operator API. The
signed-request verifier (`alondra_e2e::HttpChallengeVerifier`) appears only as machine M-SERVER-D11, and envelope cryptography is out of scope. Overlap with open tasks could not be checked
(`.scratch/audit/the plans of related work` and the open issues did not exist); `git log` of each file shows no later
fix for any finding. Relay machine ids `M-SERVER-R<n>` are kept as in the relay report.

### Part 1: daemon devices, pairing, self-update

### M-SERVER-D1 · Device approval

```toml state-machine
id = "M-SERVER-D1"
code = ["crates/daemon-server/src/auth.rs::Device", "crates/daemon-server/src/auth.rs::Auth", "crates/daemon-server/src/auth.rs::approve_service", "crates/daemon-server/src/auth.rs::revoke"]
truth = ["file:devices.json"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-server/src/auth.rs::Device` (`Device`), `PairedDevices`
  (`PairedDevices`), `Auth` (`Auth`), `crates/daemon-server/src/auth.rs` (`approved_devices` + `APPROVED` cache), `crates/daemon-server/src/auth.rs` (`save`,
  `pair`, `approve_service`), `revoke` (`revoke`), `verify_at` (`verify_at`), `guard` (`guard`).
- **Source of truth**: `devices.json` (list of `Device`). **Copies and derivatives**: `Auth.devices` in memory (one
  instance per daemon, created at `crates/daemon-server/src/domain_bootstrap.rs::over_shared`); the static `APPROVED` cache keyed by file identity
  (dev/ino/size/mtime/ctime); in each `Service`, the keys pinned in `service.toml` (`Service.devices`). Short-lived
  copies: `Auth::open(home)` at `crates/daemon-server/src/service.rs::approval_binding`, `require_approval` and `crates/daemon-server/src/views/action_results.rs::actor`.
- **States**: `Absent` | `Approved(id, key)`. Relevant product: `Approved` × `Pinned in service.toml` × `Relay
  enrollment` (M-SERVER-D5) × `Tombstone` (M-SERVER-D2).
- **Events**: `pair(code)` (single-use code, `crates/daemon-server/src/auth.rs::pair`); `approve_service(id, key)` (`approve_service`; guards: id shape,
  canonical key, no tombstone, same id means same key); `revoke(id)` (`crates/daemon-support/src/auth.rs`). No external writers while the daemon
  runs (the CLI recovery works on the daemon beforehand: `crates/cli/src/service_setup/recovery.rs`).

| from | event [guard] | to | effect |
| --- | --- | --- | --- |
| Absent | `pair` | Approved (random id) | saves `devices.json` |
| Absent | `approve_service` [no tombstone] | Approved | saves `devices.json` |
| Approved | `approve_service` [same key] | Approved | nothing written |
| Approved | `approve_service` [other key] | Approved | error |
| Approved | `revoke` | Absent | saves `devices.json` |

- **Rejected**: typed errors `ServiceApprovalError::{Revoked, Refused}`; 401 in `guard`.
- **Invariants enforced**: writer holds `ApprovalLease::exclusive` plus the mutex; save before replacing memory;
  `verify_at` checks with `Arc::ptr_eq` that the approval did not change during verification (`fixture`); handlers
  re-read the file with `signed_device` (`crates/daemon-server/src/domain_bootstrap.rs::signed_device`).
- **Persistence and restart**: tmp+rename (no fsync). A restart re-reads the file.
- **Concurrency**: lease (flock across processes), then the `devices` mutex; `verify_at` takes only the mutex. Lock
  order (lease before mutex) is consistent in `pair`, `approve_service` and `revoke`.

### M-SERVER-D2 · Revocation tombstones

```toml state-machine
id = "M-SERVER-D2"
code = ["crates/daemon-server/src/revoked_devices.rs::RevokedDevices", "crates/daemon-server/src/revoked_devices.rs::Tombstone"]
truth = ["file:revoked-devices.json"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-server/src/revoked_devices.rs::MAX_KEPT`; writer
  `crates/daemon-server/src/service.rs::remember_revoked`.
- **Source of truth**: `revoked-devices.json` (FIFO of at most 64). **Copies**: in-memory `Service.revoked`;
  `approve_service` reads the file from scratch (`crates/daemon-server/src/auth.rs::approve_service`).
- **States**: `No tombstone` | `Tombstone(id, keys, revoked_at)`. Terminal except for FIFO eviction (`PhoneDevice`).
- **Uses**: refuses approving the same id again (`crates/relay/src/auth.rs::from_verifier`); answers a sealed «device_revoked» to direct/iroh
  requests (`crates/daemon-server/src/service.rs::handle_direct_inner`); accepts the iroh hello of a revoked device so it can be told
  once, then closes that connection (`crates/daemon-server/src/service.rs::iroh_hello_proven`, `crates/daemon-server/src/iroh_endpoint.rs::serve_connection`); a revoked connection
  never takes one of the approved devices' slots (`iroh_admission.rs`).
- **Persistence**: tmp+rename.

### M-SERVER-D3 · Direct pairing request

```toml state-machine
id = "M-SERVER-D3"
code = ["crates/daemon-server/src/direct/pairing.rs::PairingBook", "crates/daemon-server/src/direct/pairing.rs::Request", "crates/daemon-server/src/direct/pairing.rs::Status", "crates/daemon-server/src/lib.rs::direct_approval", "crates/daemon-server/src/direct/pairing.rs::State"]
truth = ["memory", "file:direct-denied.json"]
states = "crates/daemon-server/src/direct/pairing.rs::State"
variants = ["Committed", "AwaitingApproval", "Approved", "Denied"]
terminals = ["Approved", "Denied"]
```

- **Kind**: explicit. **Defined in**: `crates/daemon-server/src/direct/pairing.rs::State` (`State`, `Request`),
  `start` (`start`), `reveal` (`reveal`), `status` (`status`), `deny` (`deny`), `approve` (`approve`);
  persistence on approval in `crates/daemon-server/src/lib.rs::direct_approval` (`direct_approval`).
- **Source of truth**: `PairingBook`, in memory only; `direct-denied.json` (fingerprints of denied keys, at most
  256). On approval: `service.toml` (`add_device`), `direct-devices.json` (`remember_direct`, origin label only,
  never pruned) and `devices.json` (`approve_service`).
- **States**: `Committed` → `AwaitingApproval{nonce, code}` → `Approved{approval, signature}` | `Denied`; `Expired`
  derived (open and `now ≥ created+120 s`); `stale` (deleted on the next `start`) 10 min after being decided or 12
  min without a decision.

| from | event [guard] | to | effect |
| --- | --- | --- | --- |
| (none) | `start` [valid envelope, not denied, no other request with that device_id] | Committed | new request |
| Committed | `start` repeated identically | Committed | same request returned |
| Committed | `reveal` [open, correct commitment] | AwaitingApproval | code shown |
| AwaitingApproval | `approve` [open, persistence OK] | Approved | persists to `service.toml`, `direct-devices.json`, `devices.json`; `reload_devices` |
| open | `deny` | Denied | fingerprint written to disk |

- **Rejected**: `PairingError::{Invalid, Busy, Denied, Conflict, NotFound, Expired, Internal}`.
- **Terminals**: Approved and Denied (only `stale` deletes them). Nothing reopens them.
- **Persistence and restart**: the whole book is lost; a client that was polling receives `NotFound`.
- **Concurrency**: one `std::sync::Mutex` for the book; `approve` holds it during persistence (service-config flock,
  approval lease, file writes, `reload_devices`). The async handlers `start`, `status`, `reveal` and
  `pending_devices` take the same mutex on the tokio thread (`crates/daemon-server/src/direct.rs::start_pairing`, `crates/daemon-server/src/domain_bootstrap.rs::pending_devices`),
  so they can block a worker while an approval runs. This is an observation, not an invalid state.

### M-SERVER-D4 · Local terminal pairing

```toml state-machine
id = "M-SERVER-D4"
code = ["crates/daemon-server/src/auth.rs::Auth", "crates/client-transport/src/local.rs::Pairing", "crates/daemon-server/src/domain_bootstrap.rs::revoke_device"]
truth = ["memory", "file:tui-device"]
```

- **Kind**: implicit, two processes. **Defined in**: daemon `crates/relay/src/auth.rs::from_verifier` (codes in `Auth.pairing`, TTL 600 s),
  routes `crates/daemon-server/src/domain_bootstrap.rs::new_pairing`; client `crates/client-transport/src/local.rs::PAIRING_LOCK_FILE`.
- **Source of truth**: codes in daemon memory; on the client `tui-device` plus the key file, serialized across
  processes with `tui-pairing.lock` (flock; the file stays but the lock dies with the process).
- **States (client)**: `Unpaired` → (lock) code → `/pair` → deletes `tui-device` → writes the key → writes
  `tui-device` → `Paired`. A cut in the middle leaves «no device» and the next start pairs again
  (`crates/client-transport/src/local.rs::pair`); the daemon keeps an orphan device «Terminal (…)» that expires by disuse.
- **Recovery**: «wrong signature» and, since G9, «device not paired» trigger one new pairing per process
  (`Rejection`, `local.rs`); the TUI says so once (F-CLIENTS-R4).

### M-SERVER-D5 · Relay enrollment

```toml state-machine
id = "M-SERVER-D5"
code = ["crates/daemon-server/src/service.rs::reserve_enrollment", "crates/daemon-server/src/service.rs::activate_enrollment", "crates/daemon-server/src/service.rs::refuse_enrollment", "crates/daemon-server/src/service.rs::revoke_enrollment", "crates/daemon-server/src/service/relay.rs::enroll"]
truth = ["sqlite:service_enrollments"]
states = "crates/daemon-server/src/service.rs::EnrollmentDecision"
variants = ["New", "Pending", "Active", "Revoked", "Refused"]
terminals = ["Revoked", "Refused"]
```

- **Kind**: explicit, SQLite. **Defined in**: `crates/daemon-server/src/service.rs::EnrollmentDecision` (`EnrollmentDecision`), `reserve_enrollment`
  (`reserve/activate/revoke_enrollment`), `enrollment_active` (`enrollment_active`); loop in `crates/daemon-server/src/service/relay.rs::enroll`
  (`enroll`), `sync_revocations` (`sync_revocations`), `keep_registered` (`keep_registered`).
- **Source of truth**: table `service_enrollments(device_id, signing_key, state)` in `service-receipts.sqlite`;
  relay-side copies are covered by the relay part.
- **States**: `none` → `pending` → `active` | `revoked` | `refused`. `revoked` and `refused` are terminal for that id
  (a new id is needed).

| from | event [guard] | to | effect |
| --- | --- | --- | --- |
| none | reserve [no row] | pending | before any network write |
| pending | POST OK and still approved | active | |
| pending | POST OK but revoked meanwhile | revoked | DELETE on the relay |
| pending | POST 409 or 400 | refused | `GET /devices` shows `relay_refused` |
| pending | no answer, transport error, 401/403/429/5xx | pending | the round fails; the next one sends the same POST |
| refused | `sync_revocations` [no longer approved] | none | row deleted, nothing sent (the relay never held it) |
| any row not (`active`, `pending` or `refused`, and approved) | `sync_revocations` | revoked | DELETE on the relay |

  Since G11 a `pending` row is sent again (F-SERVER-D1): the relay answers a repeat of the same device, key, owner
  and Mac as the enrolment it has and refuses an ID it revoked, so the retry never revives a revoked device.
- **Effects of revoked**: deletes push bindings, Live Activity keys and preferences (`crates/daemon-server/src/service.rs::revoke_enrollment`).
- **Concurrency**: approval lease plus IMMEDIATE transaction.

### M-SERVER-D6 · Composite revocation

```toml state-machine
id = "M-SERVER-D6"
code = ["crates/daemon-server/src/domain_bootstrap.rs::revoke_device", "crates/daemon-server/src/device_expiry.rs::sweep", "crates/daemon-server/src/service/relay.rs::sync_revocations"]
truth = ["derived"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-server/src/domain_bootstrap.rs::revoke_device` (`revoke_device`), `revoke_device` (route DELETE
  `/devices/{id}`, local only; since G9 it refuses this Mac's own terminal with `own_terminal`, F-SERVER-D4);
  `crates/daemon-server/src/device_expiry.rs::sweep` (sweep by disuse / the relay forgot the registration);
  `crates/daemon-server/src/service/relay.rs::unpair_account_removals` (account removals).
- **Steps**: the daemon records the revocation locally (M-SERVER-D1, M-SERVER-D2), reloads its devices, and the
  relay loop propagates it to the relay (`sync_revocations`). The keys stay in `service.toml` on purpose.

### M-SERVER-D7 · iroh fingerprints

```toml state-machine
id = "M-SERVER-D7"
code = ["crates/daemon-server/src/iroh_terminals.rs::IrohTerminals", "crates/daemon-server/src/service/relay.rs::keep_device_iroh_nodes_bound"]
truth = ["file:iroh-terminals.json", "file:iroh-relay.json"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-server/src/iroh_terminals.rs::Hello`; `crates/daemon-server/src/service.rs::has_relay`; `crates/daemon-server/src/service/relay.rs::keep_iroh_endpoint_bound`.
- **Source of truth**: `iroh-terminals.json` (device_id → node + hello signature + optional `node_proof`, the
  endpoint key's signature over the device ID, checked against the connection before the hello is accepted);
  bindings already made on the relay are in memory (`relay.devices_bound`, the whole hello sent per device for the
  current epoch), as is whether the relay's last bootstrap announced `iroh_node_proof` (`relay.iroh_node_proof`,
  false until a bootstrap says so). Pruned on read (`hellos(keep)`) to the still-approved devices. Every
  iroh stream goes through `handle_direct`, which checks the approval again. `iroh-relay.json` holds the URL of the iroh
  relay the last bootstrap named: the next start uses it before the relay answers, and a bootstrap that names another
  one, or none, replaces or deletes it.
- **Transitions**: `record` rewrites a device's hello when its node changes or it brings its first `node_proof`; a
  later hello without one keeps the proof held. The proof goes to the relay only while it announces it reads it, so
  a change of node, of proof or of that announcement binds the device again in the same epoch.

### M-SERVER-D13 · iroh connection admission

```toml state-machine
id = "M-SERVER-D13"
code = ["crates/daemon-server/src/iroh_admission.rs::Admission", "crates/daemon-server/src/iroh_admission.rs::Slot", "crates/daemon-server/src/iroh_endpoint.rs::serve_connection"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `crates/daemon-server/src/iroh_admission.rs::Limits`; used in `crates/daemon-server/src/iroh_endpoint.rs::serve_connection`.
- **Source of truth**: `Admission.held` under one mutex (`crates/daemon-server/src/iroh_admission.rs::Held`): the connections waiting for
  their hello (`greeting`, in arrival order) and the connections of each approved device (`devices`, in arrival
  order) with their total (`established`). Device approval itself is read from M-SERVER-D1/D2 at the hello
  (`crates/daemon-server/src/service.rs::iroh_hello_proven`), never kept here.
- **States** of a connection: `Greeting` (accepted, no hello yet) → `Established(device)` (an approved device proved
  its hello) | `RevokedGreeting` (a revoked device proved its hello; it keeps its greeting slot) | closed.
- **Transitions**: `greet` (`MAX_JOURNAL_ACCEPTS`) puts every accepted connection in `greeting`; at 16 it first closes the oldest
  waiting one with code 3 (busy). `establish` (`InFlightSet`) moves a proven connection of an approved device to
  `devices`: at 4 for that device it closes that device's oldest with code 3; with 64 established in total it
  refuses (`None`), and the hello closes the new connection with code 3 without answering it
  (`crates/daemon-server/src/iroh_endpoint.rs::hello`). A revoked device stays in `greeting`, gets one request answered (the sealed
  `device_revoked`) within the same hello deadline, and is closed with code 1 (`crates/daemon-server/src/iroh_endpoint.rs::hello`). An
  established connection whose device stops being approved is closed with code 1 after the answer that says so
  (`crates/daemon-server/src/iroh_endpoint.rs::answered`).
- **Way out**: every slot is given back when its `Slot` drops (`load_or_create_key`): the connection ends, its hello times out
  (`HELLO_TIMEOUT`, 5 s, closed with code 2) or it is closed as above. A slot already evicted is not found by id
  on drop and counts nothing twice.
- **Persistence**: none; a restart starts empty and terminals dial again.
- **Concurrency**: `greet`, `establish` and `Drop` each hold the mutex for the whole change; ids are monotonic, so a
  late drop never removes a newer connection.

### M-SERVER-D8 · Push recipients

```toml state-machine
id = "M-SERVER-D8"
code = ["crates/daemon-server/src/service.rs::activity_phones", "crates/daemon-server/src/push.rs::Push", "crates/daemon-server/src/activity_push/schedule.rs::Phone"]
truth = ["derived", "sqlite:service_activity_keys", "sqlite:service_push_bindings", "sqlite:service_push_preference_revisions", "sqlite:service_push_preferences"]
```

- **Kind**: implicit.
- **Encrypted (service)**: `crates/daemon-server/src/service.rs::activity_phones`: for each device in `service.toml`, approved in memory plus
  enrollment `active` plus binding. Live Activity: `crates/daemon-server/src/activity_push/schedule.rs::phones` replaces the phone list on every
  round.
- **Legacy (direct APNs)**: `crates/daemon-server/src/push.rs::Push`, used when there is no `service.toml`
  (`crates/daemon-server/src/domain_delivery.rs::deliver_user_runtime`, `crates/daemon-server/src/push_alerts.rs`).

### M-SERVER-D9 · Self-update

```toml state-machine
id = "M-SERVER-D9"
code = ["crates/daemon-server/src/updates.rs::plan", "crates/daemon-server/src/updates.rs::Updater", "crates/daemon-server/src/updates.rs::record_attempt"]
truth = ["file:auto-update.json"]
```

- **Kind**: implicit. **Defined in**: `crates/daemon-server/src/updates.rs::Known`; `alondra_core::update::{Attempt,
  Status}`.
- **Source of truth**: `auto-update.json` (last `Attempt{version, at, ok, detail, attempts}`, written to a temporary
  file and renamed since G11); `KNOWN` in memory (last version seen).
- **States**: `Up to date` | `Available` → `Updating (brew)` → `Attempted(version, ok, attempts)`. Since G11
  (F-SERVER-D7) `plan()` upgrades a version again after a failure once `Attempt::retry_at` passes (30 min, 2 h,
  8 h after the 1st, 2nd and 3rd failure) and never after a success or the fourth failure (`gave_up`): that
  version then waits for the next one. The check loop sleeps until the next retry when it comes before 6 h.

### M-SERVER-D14 · Program updates

```toml state-machine
id = "M-SERVER-D14"
code = ["crates/daemon-server/src/program_updates.rs::Programs", "crates/core/src/program_updates/record.rs::Record", "crates/core/src/program_updates.rs::held_providers"]
truth = ["file:program-updates.json"]
states = "crates/core/src/program_updates/record.rs::Step"
variants = ["Waiting", "Installing"]
initial = "Waiting"
transitions = ["Waiting -> Installing", "Installing -> Waiting"]
```

- **Kind**: explicit. **Defined in**: `crates/core/src/program_updates/record.rs::Record` (what may happen),
  `crates/daemon-server/src/program_updates.rs::Programs` (the one writer, which runs the updaters);
  `crates/alondrad/src/program_machinery.rs` answers how many turns are under way.
- **Source of truth**: `program-updates.json`, saved whole (temporary file, sync, rename) before anything acts on
  it. A file that cannot be read is renamed to `program-updates.unreadable.json`: nothing is held and the
  automatic mode is off. The turn holds are not stored apart: admission, the orchestrator and the SDK start read
  them from this file (`crates/core/src/program_updates.rs::held_providers`, `being_replaced`).
- **States**, per program: none under way → `Waiting` (turns of the program or another program's update) →
  `Installing` → none, with a `crates/core/src/program_updates/record.rs::Outcome`. A waiting update is
  dropped when what it would install is no longer offered, or ended by a window of the user's own. It is cancelled
  until its updater is about to start (`launched` in the record), also in `Installing`.
  `Installing` goes back to `Waiting` only when a turn began before the updater was started.
- **Restart**: a `Waiting` update goes on waiting. An `Installing` one is never run again: the daemon waits for
  its updater's process if it still runs, then asks the program its version and records how it ended. The process
  is known by its number and when it started, so another one that got the number is not waited for. A panic in
  the thread that watches an updater ends the same way, with the daemon still up.

### M-SERVER-D10 · Relaunch after the binary is replaced

```toml state-machine
id = "M-SERVER-D10"
code = ["crates/daemon-server/src/relaunch.rs::Watcher", "crates/daemon-server/src/relaunch.rs::watch", "crates/alondrad/src/lib.rs::relaunch_now"]
truth = ["memory", "file:startup-failures.json"]
states = "crates/daemon-server/src/relaunch.rs::Check"
variants = ["Unchanged", "Relaunch", "Rejected"]
```

- **Kind**: explicit. **Defined in**: `crates/daemon-server/src/relaunch.rs::Check`; `crates/alondrad/src/lib.rs::test_push`,
  `supervise`.
- **States**: `Running(identity)` → binary changed → preflight → `Relaunch` (exits with 75 via `exit::now`, without
  draining) | `Rejected(identity, t)` (retried after 10 min). If the binary changes during preflight, the result is
  discarded (`run`). `startup-failures.json` (host crate) counts failed starts.

### M-SERVER-D11 · Service HTTP challenge verifier

```toml state-machine
id = "M-SERVER-D11"
code = ["crates/e2e/src/lib.rs::HttpChallengeVerifier"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `crates/e2e/src/lib.rs::HttpChallengeVerifier`; used in `crates/relay/src/auth.rs::from_verifier`
  (`/service/approve-device`).
- **State**: random per-process `epoch`, nonces used until `timestamp+skew`, clock high-water mark (a clock that
  goes backwards stops accepting requests until it catches up). The nonce is recorded only with a valid signature.

### M-SERVER-D12 · Pending service pairing (CLI, context only)

```toml state-machine
id = "M-SERVER-D12"
code = ["crates/cli/src/service_pair.rs::Pending", "crates/cli/src/service_pair.rs::complete_pending", "crates/cli/src/service_pair.rs::abandon_pending"]
truth = ["file:service-pairing-pending.json"]
```

- `crates/cli/src/service_pair.rs::complete_pending`: `service-pairing-pending.json` (≤10 min, `crates/relay/src/pairing.rs::MAX_TTL_MS`); continue
  or abandon (abandoning revokes through DELETE `/devices/{id}` on the daemon). A 410 from the daemon (tombstone)
  makes it discard the pending pairing.

### Findings (devices part)

#### F-SERVER-D1 · A transient failure on the first enrollment permanently revokes a device's relay access while it still shows as paired
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium-low (only on the first POST of each device, right after pairing) · **Overlap**: none known.
**Status**: FIXED in group G11 (issue #528), validated in #628. `enroll` sends a `pending` row again (the relay answers a repeat of the same device, key, owner and Mac as the enrolment it has), `sync_revocations` leaves `pending` and `refused` rows of approved devices alone, and a 409 or 400 leaves the row `refused`, shown in `GET /devices` as `relay_refused` and in the CLI device list as «the relay refused it: pair it again from the device». No compensating DELETE: it would revoke the ID at the relay for good. Tests: `daemon-server` `service::tests::a_first_enrollment_without_a_settling_answer_is_sent_again_until_the_relay_takes_it` (503 then 201: two POSTs, no DELETE, `active`) and `an_enrollment_the_relay_refuses_says_to_pair_again_and_is_not_sent_again`; they replace `ambiguous_enrollment_is_deleted_and_never_retried`, which pinned the old behaviour. Ablation: without sending a `pending` row again the first test fails (`enrollment_active` is false after the second round), and without the 409/400 branch the second fails (`409 Conflict` comes back as an error); restored, both pass.
- **Invalid state/transition and broken invariant**: `pending` → `revoked` although nobody revoked the device. It
  ends up «approved in `devices.json` + enrollment revoked»: it gets no pushes and the relay rejects its requests,
  but `/devices` lists it as paired (`crates/daemon-server/src/domain_bootstrap.rs::devices` does not show the enrollment state).
- **Evidence**:
  1. `crates/daemon-server/src/service/relay.rs::enroll` reserves `pending` before the POST.
  2. `enroll` a `?` on `send`/`error_for_status` exits without going through activate or revoke.
  3. `keep_registered` invalidates the epoch.
  4. On the next round, `sync_revocations` `sync_revocations` revokes every row that is not `active` and sends DELETE.
  5. `crates/daemon-server/src/service.rs::reserve_enrollment` a `revoked` row returns `Revoked` and `enroll` skips it (`crates/daemon-server/src/service/relay.rs::enroll`).
  6. No code puts a row back to `pending`.
- **Minimal sequence**:
  1. Approve phone `phone-x` (invitation or direct pairing); `reload_devices` → `resync`.
  2. `keep_registered`: bootstrap OK → `enroll` reserves `pending`.
  3. POST `/v1/devices` fails (connection cut, 5xx, 429, the relay restarts, or the daemon relaunches to update
     between the reservation and the response).
  4. Next round: `sync_revocations` → `revoked` + DELETE.
  5. `phone-x` gets no pushes and cannot use the relay; the direct/iroh path keeps working.
- **Impact**: the user believes the phone is paired; outside the LAN it does not work and there is no warning. It
  is fixed only by pairing again with another id. The test at `service.rs:~5700-5795` fixes this behavior for the
  ambiguous case («no implicit re-enrollment after ambiguous outcome»), but the code treats a safe failure
  (connection refused before anything was sent) the same as an ambiguous one.
- **Deterministic test and ablation**: a `Service` test with the in-process fake relay (as at `crates/daemon-server/src/service.rs`)
  answering 503 to the first POST and 204 afterwards; call `keep_registered` twice and check
  `enrollment_active("phone-x")`. It fails today (the row stays `revoked`). Ablation: remove the
  `pending`→`revoked` part of the fix.
- **Expected fix and files**: tell «not sent / definitively rejected» (go back to `none` or retry) from «possibly
  applied» (compensating DELETE, then retry with the same id, since the signed DELETE leaves the relay in a known
  state), and show the enrollment state in `/devices`. Files: `service/relay.rs`, `service.rs` (Journal),
  `crates/daemon-server/src/domain_bootstrap.rs::devices`.

#### F-SERVER-D4 · If the Mac's own terminal is revoked, the TUI stays on «device not paired» forever
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low · **Overlap**: none known.
**Status**: FIXED in group G9 (issue #526), with the default decision (not allowed). The device list (`GET /devices`, which the Mac app's Settings and the CLI's device list read) leaves out the device in `tui-device`, and `DELETE /devices/{id}` refuses it with `own_terminal` (409) before touching anything (`domain_bootstrap.rs`, `device_expiry::own_terminal`). A terminal already removed pairs again by itself (F-CLIENTS-R4). Test: `daemon-server` `domain_bootstrap::tests::this_macs_own_terminal_is_neither_listed_nor_unpaired`. Ablation: without the guard in `revoke_device` the test fails (200 and the terminal unpaired); restored, it passes.
- **Invalid state/transition and broken invariant**: `tui-device` points to a revoked device; every signed request
  gets 401 and there is no way out from the interface.
- **Evidence**:
  1. `crates/relay/src/auth.rs::from_verifier` / `from_verifier` (401 «device not paired»).
  2. `crates/client-transport/src/local.rs::signer` uses the stored signer without checking it.
  3. `send` pairs again only on «wrong signature».
  4. The route `DELETE /devices/{id}` does not protect the own terminal (`crates/daemon-server/src/domain_bootstrap.rs::revoke_device`, unlike
     `crates/daemon-server/src/device_expiry.rs::due`).
  5. No CLI command deletes `tui-device` (`rg tui-device`).
- **Minimal sequence**: 1) in the Mac app, revoke «Terminal (…)». 2) any TUI screen or reply → 401. 3) same after
  restarting the TUI, until `tui-device` is deleted by hand.
- **Impact**: client unusable; recovered by deleting a file.
- **Deterministic test and ablation**: `an_unpaired_device_is_not_paired_again` (`crates/client-transport/src/local.rs`) already exists and
  fixes the current behavior; depending on the decision, a `domain_bootstrap` test that refuses to revoke the
  `tui-device`, or a `client-transport` test that offers to pair again.
- **Expected fix and files**: depends on the product decision.

#### F-SERVER-D5 · A direct request from a revoked or conflicting id reaches the user, approval fails with 500 and the client ends up seeing «Expired»
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low (the «device_revoked» notice asks for a new id) · **Overlap**: none known.
**Status**: FIXED in group G11 (issue #528), validated in #628. `direct_approval` now gives the pairing book an `admit` check, read without writing: an ID with a tombstone is `Denied` (403 `pairing_denied`) and one that `devices.json` or `service.toml` holds with other keys is `Conflict` (409 `pairing_conflict`, typed `ServiceApprovalError::OtherKey`). `start` asks it before booking, so such a request never reaches the user; `approve` asks it again and a refusal ends the request `denied` without writing anything. Tests: `daemon-server` `direct::tests::a_revoked_or_conflicting_id_is_refused_before_it_reaches_the_user` and `direct::pairing::tests::a_device_revoked_while_it_waits_ends_denied_instead_of_expiring`. Ablation: without `admit` in `start` and `approve`, the network test gets 200 with a pairing id instead of 403 `pairing_denied`, and the unit tests get `Ok` instead of `Err(Denied)`; restored, they pass.
- **Invalid state/transition and broken invariant**: an `AwaitingApproval` that cannot be approved. The user
  compares the code, approves, gets `pairing_failed`, and the client sees `AwaitingApproval` → `Expired` instead of
  «revoked» or «conflict».
- **Evidence**:
  1. `crates/daemon-server/src/direct/pairing.rs::start` `start` checks only the denied list and the in-memory book (neither tombstones nor
     `service.toml`).
  2. `approve` a persistence error becomes `Internal` without changing the state.
  3. `crates/e2e/src/lib.rs::validate_shape` `add_device` fails with «device ID already has other keys» or `approve_service` with `Revoked`.
  4. `tools/sandbox/src/phone/direct.rs::finish_direct` answers 500.
- **Minimal sequence**: 1) client `client-a` was revoked (tombstone) and asks to pair again with the same id.
  2) start + reveal OK; the Mac shows it. 3) the user approves → 500. 4) after 120 s the state is `Expired`.
- **Impact**: confusing outcome for the user.
- **Deterministic test and ablation**: unit test in `pairing.rs`: `approve` with a `persist` that returns `Err`;
  today `status` stays `AwaitingApproval`; expected is a terminal state with a reason, or `start` rejecting the id.
- **Expected fix and files**: check tombstone and key conflict in `start` (passing a query to `PairingBook`) and
  answer `Denied`/`Conflict` before bothering the user. Files: `direct/pairing.rs`, `direct.rs`, `lib.rs`.

#### F-SERVER-D7 · A failed `brew upgrade` blocks self-update of that version until another one is released
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: medium (a `brew upgrade` without network or with the Homebrew lock busy is common) · **Overlap**: none known.
**Status**: FIXED in group G11 (issue #528), validated in #628, with the default decision: 3 retries per version with a growing wait (30 min, 2 h, 8 h), then wait for the next version. `Attempt` counts `attempts` (a file without it reads as 1); `plan` takes the time and `Attempt::retry_at`; `alondra doctor` says whether it will be tried again or waits for the next version; `auto-update.json` is written to a temporary file and renamed. Test: `daemon-support` `updates::tests::a_failed_upgrade_is_tried_again_three_times_with_a_growing_wait_then_waits_for_the_next_version`. Ablation: with `plan` back to «never the same version twice» the test fails (`Nothing` instead of `Upgrade` at the first retry); restored, it passes.
- **Invalid state/transition and broken invariant**: `Attempted(v, ok=false)` is terminal for `v`.
- **Evidence**:
  1. `crates/daemon-server/src/updates.rs::plan` `if last.is_some_and(|a| a.version == latest) { return Plan::Nothing; }` without looking at `ok`.
  2. `check_once` the attempt is saved even if it failed (no network, 20-minute timeout, `brew` locked).
- **Impact**: the Mac stays on the previous version until the next one; `status` shows it.
- **Deterministic test and ablation**: unit test `plan(true, Some(NEWER), Some(&Attempt{version: NEWER, ok: false,
  ..}), Some(prefix))` → today `Nothing`.
- **Expected fix and files**: retry failures with growing wait and a per-version cap; write `auto-update.json` with
  tmp+rename. File: `updates.rs`.

### Hypotheses (devices part)

#### H-SERVER-D2 · launchd kills `brew upgrade` when the daemon relaunches during the update
`brew` is launched in the same process group (`crates/daemon-server/src/updates.rs::brew_upgrade`, no `process_group`), the plist does not set
`AbandonProcessGroup` (`launchd/alondra.plist.in`), and the watcher (`crates/alondrad/tests/relaunch.rs::drop`, every 60 s) exits with
75 as soon as the new link passes preflight, possibly before `brew` finishes (cleanup or links of other binaries)
and before `record_attempt`. Missing: confirm that launchd really kills the group when the job exits, and at which
`brew` step the link identity changes. Probable impact: `auto-update.json` not written (harmless: the new version is
already the latest) or an old keg not cleaned.

### Part 2: relay (`crates/relay`)

### M-SERVER-R1 · Pairing session per service (rendezvous mailbox)

```toml state-machine
id = "M-SERVER-R1"
code = ["crates/relay/src/pairing.rs::Mailbox", "crates/relay/src/pairing.rs::Session"]
truth = ["memory"]
```

- **Kind**: implicit (`candidate: Option` + `approval: Option` + `expires_at_ms`). **Defined in**:
  `crates/relay/src/pairing.rs::Mailbox` (struct `Session`), `Mailbox` 114-301.
- **Source of truth**: in-memory `HashMap` behind a `Mutex`. No persistence: a relay restart loses all sessions in
  progress (the Mac and the phone get `404 pairing_not_found`). No copies.
- **States**: `Open` (no candidate) → `Candidate` → `Approved` → `Expired` (implicit: `expires_at_ms <= now`,
  deleted lazily on the next `open`, `crates/relay/src/pairing.rs::open`).
- **Events**: `POST /v1/pairings` (Mac, `crates/e2e/src/lib.rs::authenticated_header`) → `open`; `POST …/candidates` (phone, with account token
  and proof of its key, `crates/e2e/src/lib.rs::verify_signature`) → `candidate`; `POST …/approval` (Mac; verifies the approval signature
  with its registered key and that the phone is already enrolled through `/v1/devices`, `crates/agent-application/src/lib.rs::codex_message`) →
  `approve`; `GET …/approval` (phone, `crates/agent-application/src/lib.rs::Witnessing`); `GET /v1/pairings/{id}` (Mac, `crates/agent-application/src/lib.rs::with_context`).

| from | event [guard] | to |
| --- | --- | --- |
| Open | candidate [correct secret, same owner, envelope bound to the session] | Candidate |
| Candidate | candidate (same candidate: idempotent; different: `candidate_exists`) | Candidate |
| Candidate | approval [approval bound to candidate, owner, Mac and expiry] | Approved |
| Approved | approval (same proof: idempotent; other: `approval_exists`) | Approved |

- **Rejected**: typed `&'static str` errors → 404/409/400.
- **Terminals**: `Expired` and purge. Nothing reopens them.
- **Invariants**: one candidate and one approval per session (per code).
- **Purge**: `purge_device`/`purge_owner` (`crates/relay/src/pairing.rs::purge_owner`) run only from operator removals
  (`crates/relay/src/operator.rs::purge`).

### M-SERVER-R2 · Device registry (phones, Macs, closed accounts)

```toml state-machine
id = "M-SERVER-R2"
code = ["crates/relay/src/auth.rs::DeviceRegistry", "crates/relay/src/auth.rs::persist_registry_at", "crates/relay/src/auth.rs::enroll_mac"]
truth = ["file:registry.json"]
```

- **Kind**: implicit composite. **Defined in**: `DeviceRegistry` `crates/relay/src/auth.rs::DeviceRegistry`; persistence `persist_registry_at`
  `crates/relay/src/auth.rs::persist_registry_at` (atomic write + directory fsync).
- **Source of truth**: the registry JSON (single file) plus an in-memory copy behind a `Mutex`. **Copies that can
  diverge**: `live-activity.json` (M-SERVER-R6) holds phone→Mac pairings that are pruned against this
  registry. Removals and closed accounts arrive only through the operator API and live in the JSON
  (`closed_owners`, `removals_seq`).
- **States per phone id**: `Unknown` → `Enrolled(owner, mac)` → `Revoked` (`revoked_ids`). An unknown id with client
  format can be pre-revoked (`crates/relay/src/auth.rs::revoke`).
- **States per Mac id**: `Unknown` → `Enrolled` (the pilot Mac's `agreement_key` is completed once,
  `crates/relay/src/auth.rs::enroll_mac`) → `Revoked` (`revoked_mac_ids`). Per account: `Open` → `Closed` (`closed_owners`, only
  `Removal::Owner`).
- **Events**: `enroll` (`crates/relay/src/auth.rs::enroll`, write gate), `revoke` (548-596, write gate), `enroll_mac` (825-862,
  atomic through the `Mutex`), `revoke_mac` (964-995, write gate), `apply_removals`/`reconcile_removals`
  (881-947).
- **Rejected**: typed errors (`EnrollmentError::Conflict`, `AccountGateError`, `RegistryUnavailable`).
- **Invariants enforced at load** (`crates/relay/src/auth.rs::from_verifier`): no id both active and revoked, no id both Mac and phone,
  every phone has its Mac, push only for active devices, unique iroh bindings. At run time they hold because every
  mutation checks the same under the `Mutex`.
- **Persistence and restart**: everything survives. A write failure poisons the registry (`registry_poisoned`,
  `crates/relay/src/auth.rs::persist_registry`): every route answers 503 until restart, because the in-memory rollback is not reliable if the
  failure came after the `rename`.
- **Concurrency**: `device_gate: RwLock` in `Server`; revocations and bindings take write; push/activity sends take
  read and keep it until APNs accepts (`crates/alondrad/src/lib.rs::empty_new_home_selects_domain_startup`), so a finished revocation is never followed by a send. No
  read re-entrance (checked: `retry_owed`→`push`→`flush` does not take the gate again; the scheduled task takes it in
  another task).

### M-SERVER-R3 · Per-phone push registration

```toml state-machine
id = "M-SERVER-R3"
code = ["crates/relay/src/auth.rs::register_push", "crates/relay/src/auth.rs::unregister_push", "crates/relay/src/auth.rs::forget_dead_push"]
truth = ["derived"]
```

- **Kind**: implicit: `push[device]` + `push_sessions[device]` + `push_ended ∋ device`. `crates/relay/src/auth.rs::DeviceRegistry`.
- **States**: `None` (never registered) / `Registered(token, binding, session?)` / `Ended` (the relay ended it on
  purpose, so the Mac receives `410` and can forget the binding, `crates/alondrad/src/lib.rs::unexpected_connector_or_outbox_exit_stops_listener`).
- **Events**: `register_push` (supersedes registrations of the same token with the same Mac and owner,
  `crates/relay/src/auth.rs::register_push`); `unregister_push` (with the binding, 659-681); `forget_ended_session_push` (only from the
  operator's ended push sessions, `crates/relay/src/operator.rs::ended_push_sessions`, 715-734, compares `sid`); `forget_dead_push` (APNs says
  token dead; compares the token, 763-777); revocations (delete push and insert `push_ended`).
- **Invariant**: a revoked device keeps no push (every revocation route deletes it in the same write).

### M-SERVER-R4 · Account removal sequence from the account source

```toml state-machine
id = "M-SERVER-R4"
code = ["crates/relay/src/auth.rs::RemovalsApplied", "crates/relay/src/auth.rs::apply_removals"]
truth = ["derived"]
states = "crates/relay/src/auth.rs::RemovalsApplied"
variants = ["Through", "Gap", "Behind"]
```

- **Kind**: explicit (`RemovalsApplied::{Through,Gap,Behind}`), `crates/relay/src/auth.rs::RemovalsApplied`, `crates/relay/src/auth.rs::apply_removals`; `removals_pending:
  AtomicBool` (until the first reconciliation, every route that looks at the account answers unavailable,
  `crates/relay/src/auth.rs::await_removal_source`, `crates/relay/src/auth.rs::require_active_owner`).
- **Source of truth**: `removals_seq` in the registry JSON; the external source sends the full list.
- **Transitions**: a batch with `seq ≤ held` is ignored (idempotent); a gap → 409 and a notice to the follower to
  read the full list (`crates/relay/src/operator.rs::removals`); a full list adopts its number even if lower. A removal for another
  account is skipped and logged. Nothing is ever restored. Correct as read.

### M-SERVER-R5 · iroh endpoint binding

```toml state-machine
id = "M-SERVER-R5"
code = ["crates/relay/src/auth.rs::bind_iroh_node", "crates/relay/src/auth.rs::store_iroh_node", "crates/relay/src/auth.rs::iroh_node_holder"]
truth = ["derived"]
```

- **Kind**: implicit (`iroh_nodes[id]` + `proven_iroh_nodes ∋ id`), `crates/relay/src/auth.rs::DeviceRegistry`, `crates/relay/src/auth.rs::bind_iroh_node`.
- **States**: `Unbound` / `BoundOnMacWord` / `BoundProven`. A proof signed by the endpoint key replaces a binding
  made on the Mac's word; nothing removes a proven binding. `iroh_node_holder` returns a holder only if the Mac is
  still enrolled; then `require_active_owner` applies (account closed or removals not yet read).

### M-SERVER-R6 · Live Activity per phone

```toml state-machine
id = "M-SERVER-R6"
code = ["crates/relay/src/activity.rs::Phone", "crates/relay/src/activity.rs::State"]
truth = ["file:live-activity.json"]
```

- **Kind**: composite. **Defined in**: `Phone` `crates/relay/src/activity.rs::Phone`, `State` 174-185, plan `Phone::plan` 266-279,
  `take` 580-607, `settle` 609-651.
- **Source of truth**: `live-activity.json` plus memory behind a `Mutex`, separate from the registry. `scheduled`
  (in memory) avoids two grouped sends.
- **States of `live`**: `None` / `Some(no update_token)` (started by the relay or by iOS with the app force-quit;
  cannot be ended, and blocks a new `Start` until rotation) / `Some(with token)`. Product with `reports` (active =
  any report with `active`), `pairings`, `held`, `ended`, `unsent`, `urgent_pending`, `last_*`.
- **Events**: `register`/`unregister` (phone), `record` (Mac), `take` (records the send before APNs answers),
  `settle` (APNs response), `prune` (after revocations).
- **Persistence**: everything; a write failure rolls back the in-memory change (`crates/relay/src/activity.rs::change`). Since G11
  the first `retry_owed` round, at start, and every round after it prune against the registry (F-SERVER-R4), and
  `Phone::start_unanswered` marks a start recorded before APNs answered: `Store::open` drops the activity it
  stands for (F-SERVER-R6).
- **End of a phone**: a phone stays only while a pairing reaches it or its activity still has an update token to
  end (`Phone::worth_keeping`). `register` drops the phones a moved pairing leaves without one, `prune` those the
  revocations leave, `take` and `settle` the one APNs is done with, and `Store::open` those already on disk, rewriting the file so their tokens do not outlive the restart;
  `unregister` removes the phone outright. A phone therefore holds no tokens once no pairing and no end needs them.

### M-SERVER-R15 · JWKS cache

```toml state-machine
id = "M-SERVER-R15"
code = ["crates/relay/src/jwt.rs::Verifier", "crates/relay/src/jwt.rs::refresh_for_unknown_kid"]
truth = ["memory"]
```

- `crates/relay/src/jwt.rs::CachedJwks`: fresh up to `JWKS_MAX_AGE`; an unknown `kid` forces a limited reload; reload every 5 min
  (`crates/alondrad/src/lib.rs`). No invalid states observed.

### Findings (relay part)

#### F-SERVER-R4 · If Live Activity pruning fails after a revocation, the removed Mac keeps the Live Activity alive indefinitely
**Class**: CONFIRMED (deterministic path on a write failure or a crash between two writes) · **Severity**: S2 (visible, recoverable with another revocation) · **Probability**: low (disk failure or crash in a short window) · **Overlap**: none known.
**Status**: FIXED in group G11 (issue #528), validated in #628. `retry_owed` starts every round, the first one at start, with `retry_round`, which prunes against the registry (`prune_revoked`) under the device gate before sending what is owed. Test: `relay` `activity_http_tests::a_revoked_mac_whose_reports_could_not_be_forgotten_leaves_on_the_next_round` (the write of `live-activity.json` fails because a directory takes its temporary file's place; the next round drops the revoked Mac). Ablation: without the prune in `retry_round` the test fails (`["mac-1", "mac-2"]` instead of `["mac-2"]`); restored, it passes.
- **Invalid state/transition and broken invariant**: `live-activity.json` keeps pairings and reports of a device
  the registry already revoked. Breaks «a revoked Mac does not appear in the Live Activity».
- **Evidence**:
  1. Revocations persist the registry first and then call `activity::prune_revoked` (`crates/agent-application/src/lib.rs::ObservedFact`, `crates/alondrad/src/lib.rs::supervise_with_maintenance`;
     `crates/relay/src/operator.rs::purge`).
  2. `prune_revoked` (`crates/relay/src/activity.rs::prune_revoked`) logs the `prune` error and returns, with no retry;
     `Store::change` rolls back in memory (`crates/relay/src/activity.rs::change`).
  3. Nothing prunes again: not at startup (`crates/alondrad/src/lib.rs` does not call `prune`), not `retry_owed`
     (`crates/relay/src/activity.rs::retry_owed`, send only). The next prune comes with the next revocation of any account.
  4. Meanwhile the old report with `active=true` keeps `Phone::active()` true (`crates/relay/src/activity.rs::Recorded`), so every
     report from another Mac produces `Update` and, after 7 h 45, `End`+`Start` with an alert (`crates/relay/src/activity.rs::plan`).
- **Minimal sequence**: 1) phone with Macs A (report `active=true`) and B; 2) A is revoked; the registry is written;
  3) the write of `live-activity.json` fails (disk full) or the process dies before it; 4) B keeps reporting every
  15 min → the Live Activity keeps showing A and restarts with an alert about every 8 h.
- **Impact**: persistent wrong visible state, start alerts for a removed Mac.
- **Deterministic test and ablation**: unit test on `activity::Store` with a temporary directory: register the
  phone with A and B, save an active report of A, simulate the revocation with `pairing_is_live` returning false for
  A and a failing `prune` (read-only directory), then check that a fresh start (`Store::open` + the startup prune
  the fix adds) stops counting A. Today there is no startup prune and A stays.
- **Expected fix and files**: prune at startup and on every `retry_owed` round (cheap), or prune before writing the
  registry. Files: `crates/relay/src/activity.rs`, `crates/relay/src/lib.rs`.

#### F-SERVER-R6 · A crash between `take` and the send leaves `live = Some(no token)` and blocks the start for up to 7 h 45
**Class**: CONFIRMED (needs a process crash; deterministic path) · **Severity**: S3 · **Probability**: low · **Overlap**: none known.
**Status**: FIXED in group G11 (issue #528), validated in #628. `apply(Start)` sets `Phone::start_unanswered`, `settle` and `register` clear it, and `Store::open` takes a start still unanswered as never sent: it drops the activity without a token and leaves the phone owing a push, so the next start waits only the 10-minute start spacing. Tests: `relay` `activity::tests::a_start_the_relay_stopped_before_apns_answered_does_not_hold_the_next_one` and `a_start_apns_answered_stays_started_across_a_restart`. Ablation: without `forget_unanswered_start` in `Store::open` the test fails (`[]` instead of `[Start]`); restored, it passes.
- **Invalid state/transition and broken invariant**: the relay believes there is a Live Activity it started when
  none was ever sent.
- **Evidence**: `take` persists the plan as sent before calling APNs (`crates/relay/src/activity.rs::take`; `apply` 283-297 sets
  `live = Some(Live{update_token: None})`); `settle` (580-620) is the only thing that undoes it after a failed
  `Start`. After a crash, `plan` cannot end or update without a token and starts again only in the rotation branch
  (`crates/relay/src/activity.rs::plan`), that is 7 h 45 later, unless the phone registers again (`register` overwrites `live`,
  455-459).
- **Impact**: no Live Activity for hours after an unlucky restart.
- **Deterministic test and ablation**: unit test on `Store`: `take` with a planned `Start`, no `settle`, reopen the
  `Store` from the file and check that the next active report produces `Start`. Today it does not.
- **Expected fix and files**: store the `Start` as pending confirmation (with its instant) and treat it as not
  started if there is no `settle` in a window; or do not persist `live` until `settle`. File:
  `crates/relay/src/activity.rs`.

## Clients: terminal, transport, MCP and Apple apps (`CLIENTS`)

Scope: audited at commit `1567967b9`, read-only, nothing executed. Rust part: `crates/client-transport`, `crates/client-port`, `crates/view-model` (`action_id`, `action_outcome`), `crates/cli-tui`, `crates/cli` (`account`, `mac connect`, `device`, `service_pair`), `crates/cli-mcp`. Apple part: `apple/Data/*` (Sync, Transport, Pairing, Iroh, Feed, Notifications, LiveActivity, Account, Attachments), `apple/Features/Sources`, `apple/Contract`, `apple/iOS`, `apple/macOS`, `apple/iOSLiveActivity`, `apple/iOSNotificationService`. Ids `M-CLIENTS-R…`/`F-CLIENTS-R…`/`H-CLIENTS-R…` are the Rust part; `M-CLIENTS-A…`/`F-CLIENTS-A…`/`H-CLIENTS-A…` are the Apple part. Not audited in depth: `crates/cli/src/service_setup/recovery.rs` (replacement of the Mac identity, a durable multi-phase operation); it belongs more to the Mac than to the client.

### Part 1 · Rust clients (terminal UI, transport, CLI, MCP)

Note on dead code: the TUI process never calls `select_relay` (only the delivery command with `--mac` does, `crates/cli/src/delivery.rs::run`), so in the TUI `transport().relay()` and `relay_target()` are always `None`. The relay branches of `Client::for_tui` (`crates/client-port/src/client.rs::for_tui`), of the local tab name (`crates/cli-tui/src/tui.rs::mac_tab`) and of `crates/cli-tui/src/tui/draw.rs::draw_head` are dead code in the TUI. If revived, the "local" tab would mix views of the remote Mac with the pairing notices and daemon identity of the local daemon (`start_pairing_feed`/`start_identity_feed` always use the local daemon, `crates/cli-tui/src/tui.rs::start_identity_feed`). Not reachable today.

### M-CLIENTS-R1 · TUI optimistic answers (`Optimistic`)

```toml state-machine
id = "M-CLIENTS-R1"
code = ["crates/cli-tui/src/tui/optimistic.rs::Optimistic", "crates/cli-tui/src/tui/optimistic.rs::Sending", "crates/cli-tui/src/tui/optimistic.rs::Applied"]
truth = ["memory"]
```

- **Kind**: explicit (struct with two maps). **Defined in**: `crates/cli-tui/src/tui/optimistic.rs::reconcile`; used in `crates/cli-tui/src/tui.rs::submit_view_request` (send), `2356-2442` (answer), `2444-2483` (timer), `2075` (reconcile).
- **Source of truth**: TUI process memory, one per Mac tab (`App.optimistic`, `crates/cli-tui/src/tui.rs::App`). Since G9 (issue #526) the automatic restart carries the `Sending` entries of every tab to the new process in `Restore::unconfirmed` (`MacAnswers` per Mac id), and `take_over` resumes them due at once. An entry whose request carries a secret (an account key, a secret card answer) is never written to the restore file: its card shows again in the new process unless the daemon applied it, and the file is a new `0600` file with a random name, created without following links (`restore.rs`). **Copies and derivatives**: the daemon keeps a receipt per `command_id` (UUID v4, `crates/client-port/src/client.rs::a_stored_file_is_read_chunk_by_chunk_and_a_change_between_chunks_stops_it`).
- **States** per command: `Sending{failures, retry_at: None}` (attempt in flight or just created), `Sending{retry_at: Some}` (waiting for retry), `Sending{overdue: true}` (30 s without confirmation; the card comes back unless `received`), `received` (the daemon answered `in_progress`: it holds the answer and still applies it; stored with a serde default), then removed. Per card: `Applied{version, epoch}` (hidden until a view with another version arrives).
- **Events, guards, effects**:

| From | Event [guard] | To / effect |
|---|---|---|
| none | `begin` (submit) [no equal action in flight] | Sending; card hidden; POST /actions |
| Sending | equal submit [`same_action`: same action_id, option_id, input] | same command, `again`: began=now, overdue=false; the same request is resent |
| Sending | response Unsent/Unanswered | `failed`: retry_at = now + 1,2,4,8,15,15... s |
| Sending | response Running (`in_progress`) | `running`: received=true, then as `failed` |
| Sending (retry_at <= now) | tick | `due`: the same `command_id` is resent |
| Sending | 30 s without confirmation [not received] | overdue=true; the card returns with a notice; keeps retrying without limit |
| Sending | 30 s without confirmation [received] | overdue=true; the card stays out; a pending notice says the Mac received the answer and still applies it; keeps asking |
| Sending | response Done/Started | removed; Applied{version = current home} |
| Sending | response Refused/Failed/Unknown/Changed | removed; the card returns if it was not already back (a received answer's card is still out, so it returns) |
| Sending/Applied | view of another `data_epoch` | removed without notice |
| Applied | view with a version different from the stored one | removed (the view wins) |

- **Rejected**: a response for an already removed command makes `settle` return None and an empty `Settled` is used (`crates/cli-tui/src/tui.rs::view_action_done`): only the text is shown.
- **Terminals**: removed. There is no retry cap (by design: "Alondra keeps sending it").
- **Invariants**: resending reuses the `command_id` (enforced in `due`/`same_action`, and across a restart by `Optimistic::resume`). Nothing ends the process with live `Sending` entries unsaid: the restart carries them and a manual quit asks first (`quits`, `tui.rs`); a second quit quits.
- **Applied entries** (since G9): `Applied` also keeps `asked_before`, the last view ticket issued when the daemon settled it; a view answering a ticket at or below it cannot bring the card back.
- **Persistence and restart**: the automatic restart keeps the `Sending` entries (above); `Applied` entries are not carried (the new process reads a fresh view). A manual quit confirmed over them loses them.
- **Concurrency**: only the main thread mutates; POSTs run in threads (`spawn`, `crates/cli-tui/src/tui.rs::spawn`) and come back through a channel. Two POSTs of the same command can be in flight at once (equal submit during an attempt in flight); the daemon deduplicates by `command_id`.

### M-CLIENTS-R2 · Per-tab connection state of the TUI

```toml state-machine
id = "M-CLIENTS-R2"
code = ["crates/cli-tui/src/tui.rs::MacStatus", "crates/cli-tui/src/tui.rs::App"]
truth = ["memory"]
```

- **Kind**: implicit.
- **Fields**: `connected`, `offline`, `loaded` (`crates/cli-tui/src/tui.rs::App`), `view_status`, `home_view`, `screen_view_asked`, and, outside `App`, the live transport route `DirectMac::route_kind()` (`crates/client-transport/src/direct_client.rs::route_kind`, `323-336`).
- **Effective states**: Connecting (`!connected && !offline`), Connected (`connected && !offline`), Offline (`offline`). `connected && offline` is never built because both are always written together (`crates/cli-tui/src/tui.rs::on_msg`, `2100-2101`, `2191-2192`, `2196-2197`, `2211-2212`).
- **Writers**: `ViewHome(ticket, Ok/Err)` (from `load_screen_view` and from the feed thread), `ViewFeed(Ok/Err)`, `Msg::Offline` (no sender: `background_sync_error` has no callers, `crates/cli-tui/src/tui.rs::background_sync_error`). Since G9 every screen view request takes a ticket from `App.view_tickets`, shared with the feed thread, and `home_ticket` keeps the newest answered: an answer to an older request is dropped (F-CLIENTS-R3).
- **Derivatives read by the UI**: tab (`MacStatus`, `crates/cli-tui/src/tui.rs::MacStatus`, `1398-1424`: uses `offline`, `connected` and `route_kind`), red header band (`crates/cli-tui/src/tui/draw.rs::draw_head`: `offline` and `view_status`), waiting screen (`crates/cli-tui/src/tui/draw.rs::draw_waiting`: `offline`, `loaded`), terminal title (`crates/cli-tui/src/tui.rs::main_loop`). Three sources: the two booleans and the transport route, which can be `None` with `connected=true` (see F-CLIENTS-R2).
- **Persistence and restart**: none; there is no home cache on disk (overlap #387).

### M-CLIENTS-R3 · Availability probe (`AvailabilityProbe` / `ResponseObserver`)

```toml state-machine
id = "M-CLIENTS-R3"
code = ["crates/client-port/src/client/availability.rs::AvailabilityProbe", "crates/client-port/src/client/availability.rs::ResponseObserver"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `crates/client-port/src/client/availability.rs::responded`. State `{responded, finished}` per request and one shared slot per destination.
- **Transitions**: `begin_request` sets responded=false; `received` (headers arrive before the deadline) sets responded=true; `finish` when the thread ends. `check` reuses the active probe if it has not expired and does not launch a second thread.
- **Invariants**: a late response (after the deadline) does not count (`received` checks the deadline). Any HTTP response counts as "responds", including a 401/421/503 or the response of another Mac on the same IP.

### M-CLIENTS-R4 · Automatic TUI restart on a new daemon

```toml state-machine
id = "M-CLIENTS-R4"
code = ["crates/cli-tui/src/tui/version_watch.rs::decide", "crates/cli-tui/src/tui/version_watch.rs::Decision", "crates/cli-tui/src/tui/updated.rs::Watch", "crates/cli-tui/src/tui.rs::restart"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `version_watch::decide` (`crates/cli-tui/src/tui/version_watch.rs::decide`) over `Watch` (`crates/cli-tui/src/tui/updated.rs::Watch`); effect in `main_loop` (`crates/cli-tui/src/tui.rs::main_loop`) and `restart` (`crates/cli-tui/src/tui.rs::restart`).
- **Decisions**: Nothing, CheckDisk, Warn(...), Countdown, Restart. Restart when the daemon is newer, the binary on disk is that version, no restart was already done for it, and (requested with R) or (idle >= 10 s and the 3 s countdown elapsed), provided it is not `busy` or `confirming`.
- `busy` = `actions_out > 0` or an attachment uploading (`crates/cli-tui/src/tui/updated.rs::busy`). `actions_out` counts only requests in flight: +1 in `action_sent`, -1 when the response arrives (`crates/cli-tui/src/tui.rs::on_msg`, `2202-2203`).
- **Persistence and restart**: `Restore` in `$TMPDIR` (screen, selection, composer, and since G9 the unconfirmed answers of every Mac tab, F-CLIENTS-R1). An unconfirmed answer between two attempts does not hold the restart; it travels.

### M-CLIENTS-R5 · Pairing notices in the TUI

```toml state-machine
id = "M-CLIENTS-R5"
code = ["crates/cli-tui/src/tui.rs::App", "crates/cli-tui/src/tui.rs::PAIRING_POLL"]
truth = ["memory"]
```

- **Kind**: implicit. **Defined in**: `pairing: Vec<PendingDevice>` plus `pairing_answered: HashSet` (`crates/cli-tui/src/tui.rs::App`, `1426-1452`, `2230-2261`). Local feed every `PAIRING_POLL`, sends only on change.
- **Transitions**: answered, removed and marked; error, reinserted and unmarked; the feed removes the marks of devices no longer pending. Correct.

### M-CLIENTS-R6 · Local terminal signature (pairing on first use)

```toml state-machine
id = "M-CLIENTS-R6"
code = ["crates/client-transport/src/local.rs::Pairing", "crates/client-transport/src/local.rs::send"]
truth = ["file:tui-device"]
```

- **Kind**: explicit/composite. **Defined in**: `Pairing{signer cache, replaced}` plus files `tui-device`/`tui-key.pem` plus `tui-pairing.lock` (`crates/client-transport/src/local.rs::cache`, `send` at `273-284`).
- **States**: no pair, pairing (POST /pairing + /pair, device-last write), pair saved, pair cached. Repair: when the daemon answers 401 `"wrong signature"` or, since G9, `"device not paired"` (`Rejection`), once per process (`replace_rejected`); the second one leaves a notice the TUI shows once (`Transport::local_notice`).
- **Invariants**: enforced: the device file is deleted before the key is written and written last, so a cut never leaves the key of one pair with the device of another.
- **Rejected**: either reason above after the one repair of the process.

### M-CLIENTS-R7 · Direct connection to a Mac (`Connection`)

```toml state-machine
id = "M-CLIENTS-R7"
code = ["crates/client-transport/src/direct_client.rs::Connection", "crates/client-transport/src/direct_client.rs::IrohLink", "crates/client-transport/src/iroh_client.rs::Backoff", "crates/client-transport/src/iroh_client.rs::RelayWatch"]
truth = ["file:direct-macs.json"]
```

- **Kind**: composite. **Defined in**: `crates/client-transport/src/direct_client.rs::IrohLink`; backoff in `crates/client-transport/src/iroh_client.rs::Backoff`. Current HTTP route (`current: Mutex<Option<String>>`), iroh link `IrohLink{Untried, Open, Down}` plus `Backoff` plus `RelayWatch`, `learned`. **Persistence**: `direct-macs.json` (routes, keys) and the iroh "dial" per Mac (`direct-iroh.json`: endpoint, addresses, relay and `iroh_node_proof`, false when absent), under `direct-macs.lock`. `/routes` is learned once per connection when the dial is missing, the link is not open, or the stored dial lacks `iroh_node_proof`; the hello carries `node_proof` only to a Mac whose dial has it.
- **Main transitions**: Untried to Open (connects) or Down (+backoff); Open to Untried (send failure) or Down (`wrong_mac`, 60 s retention); Open stuck on relay to a new connection from a new endpoint. HTTP: a known route is used without `hello`; a new route is validated with `hello` (OtherMac is skipped, KeyChanged aborts).
- **Idempotency**: the same sealed envelope (same `request_id`) goes over iroh and, if lost midway, over HTTP; the Mac executes a `request_id` once. Each new call seals a new `request_id`.
- **Rejected**: HTTP response classification: a 200 with an openable envelope is the answer; since G9 a non-200 whose body opens as a refusal the Mac sealed (`refusal` field) is read as over iroh (`refused`: `unauthorized`, `expired`, `idempotency_conflict`, `busy` = not run, other = answered) and keeps the route; anything else counts as "sent without answer" (F-CLIENTS-R2).

### M-CLIENTS-R8 · Direct pairing with a Mac (`direct_client::Pairing`)

```toml state-machine
id = "M-CLIENTS-R8"
code = ["crates/client-transport/src/direct_client.rs::Pairing", "crates/client-transport/src/direct_client.rs::connect"]
truth = ["memory"]
```

- **Kind**: explicit by steps. **Defined in**: `crates/client-transport/src/direct_client.rs::Pairing`, and `connect` (`824-865`).
- **Steps**: start (POST /direct/pairing), reveal, wait (poll 1 s, up to 130 s), then approved (verifies the signature against `hello`) | denied | expired. `connect` saves with `remember` only after verifying.
- **Half-done case**: any transient error in the poll (`.call()?`, `crates/client-transport/src/direct_client.rs::wait`) aborts and discards the keys; see H-CLIENTS-R1.

### M-CLIENTS-R9 · Terminal relay profile and relay epoch

```toml state-machine
id = "M-CLIENTS-R9"
code = ["crates/client-transport/src/service_client.rs::Profiles", "crates/client-transport/src/service_client.rs::EpochCache", "crates/client-transport/src/client_pair.rs::pair"]
truth = ["file:terminal-service.json"]
```

- **Defined in**: `crates/client-transport/src/service_client.rs::ACTIVE`; invitation pairing in `crates/client-transport/src/client_pair.rs::pair` (candidate, approval poll, verification of the signed proof).
- **State**: `Profiles` in `terminal-service.json` under `terminal-service.lock`; process target in `ACTIVE: OnceLock` (immutable per process); `EpochCache{generation, value}`.
- **Retries**: only GET after a 401 with a proven new epoch; POST is never repeated (`crates/client-transport/src/service_client.rs::call`).
- Used only by the Mac-connect command and by the delivery command with `--mac`.

### M-CLIENTS-R10 · Account session in the CLI

```toml state-machine
id = "M-CLIENTS-R10"
code = ["crates/cli/src/account.rs::SessionState", "crates/cli/src/account.rs::AccountLock", "crates/cli/src/account.rs::SERVICE_TOKEN_CACHE"]
truth = ["derived"]
states = "crates/cli/src/account.rs::SessionState"
variants = ["Active", "PendingRevocation"]
```

- **Kind**: explicit. **Defined in**: `SessionState{Active, PendingRevocation}` in the keychain plus `AccountLock` (per-user global flock) plus `SERVICE_TOKEN_CACHE` (`crates/cli/src/account.rs::SERVICE_TOKEN_CACHE`, `464-535`, `596-656`, `896-1012`).
- **Transitions**: login (revokes and deletes the previous one, then saves Active); refresh (persist the rotated refresh token before `userinfo`, `508-535`); logout: Active to PendingRevocation (persisted) to revocation to deletion; resumable.
- **Rejected**: only `invalid_grant` (400/401) is treated as an expired session (`493-506`); network failures keep the session.
- Keycloak with `revokeRefreshToken=false` (`apple/Data/Account/Sources/Auth/OIDCConfiguration.swift::OIDCConfiguration`): the predecessor stays valid, so two concurrent refreshes do not drop the session. No findings.

### M-CLIENTS-R11 · Device pairing from the Mac (device invite command)

```toml state-machine
id = "M-CLIENTS-R11"
code = ["crates/cli/src/service_pair.rs::Pending", "crates/cli/src/service_pair.rs::complete_pending", "crates/cli/src/service_pair.rs::abandon_pending"]
truth = ["file:service-pairing-pending.json"]
```

- **Kind**: composite and durable. **Defined in**: `service-pairing-pending.json` plus the device in `service.toml` plus local approval plus registration in the relay plus proof handover (`crates/cli/src/service_pair.rs::complete_pending`, `625-787`).
- **Resumable**: if a non-expired pending exists, `complete_pending` repeats the idempotent steps; if it expired, `abandon_pending` revokes in the relay (tombstone first), removes it from config, deletes local state and deletes the pending. A 410 from local approval (device removed) abandons. No findings; the pending is only resumed when the command is run again.

### M-CLIENTS-R12 · Delivery of MCP calls from nodes and the orchestrator

```toml state-machine
id = "M-CLIENTS-R12"
code = ["crates/cli-mcp/src/mcp.rs::submit", "crates/cli-mcp/src/mcp.rs::send_command", "crates/cli-mcp/src/mcp.rs::send_command_once"]
truth = ["memory"]
```

- **Kind**: explicit per call. **Defined in**: `crates/cli-mcp/src/mcp.rs::send_command_once`. `submit` (waits while the daemon is older, up to 1 h, resending the same command) to `send_command` (cards: up to 3 sends 1 s apart; others: 1) to `send_command_once` (reads `data_epoch` from /capabilities and sends).
- **`command_id`**: cards with `interaction_id` use `mcp-{tool}-{interaction_id}` (`1149-1160`); others use `mcp-native-sha256(operation, tool)`, with operation = hash of native `threadId/sessionId/callId` or of `{server instance, JSON-RPC id}` (`1137-1147`, `1873-1883`).
- **Receipts** at the daemon per `(actor, command_id, data_epoch)` with a payload digest: same payload gives `replayed`; different gives `idempotency_conflict` (`crates/store-sqlite/src/command.rs::stage`). A refusal leaves no receipt, so resending corrected with the same `interaction_id` works.
- **Quoted images** are copied by SHA-256 (`crates/client-port/src/doc_images.rs::copy`, `122-135`), so an identical resend produces the same payload. No confirmed findings; see H-CLIENTS-R2/R3.

### M-CLIENTS-R13 · Delivery failure classification (shared)

```toml state-machine
id = "M-CLIENTS-R13"
code = ["crates/client-port/src/client.rs::Delivery", "crates/client-port/src/client.rs::CommandFailure", "crates/client-port/src/client.rs::delivery"]
truth = ["derived"]
states = "crates/client-port/src/client.rs::Delivery"
variants = ["Unsent", "Unanswered", "Running", "Unknown", "Answered"]
```

- `Delivery{Unsent, Unanswered, Running, Unknown, Answered}` and `CommandFailure{Rejected, Uncertain}` (`crates/client-port/src/client.rs::CommandFailure`), plus `transport.delivery` (`crates/client-transport/src/lib.rs::delivery`, `crates/client-transport/src/local.rs::never_left`). The TUI, the CLI and the MCP use it to decide whether to retry.

### M-CLIENTS-R14 · Sending a crash report (`sending.json`)

```toml state-machine
id = "M-CLIENTS-R14"
code = ["crates/cli-report/src/report/send.rs::Sending", "crates/cli-report/src/report/send.rs::send_to", "crates/cli-report/src/report/send.rs::keep", "crates/cli-report/src/report/send.rs::postpone", "crates/engine-ports/src/reports.rs::retry_pending", "crates/daemon-engine/src/report_held_card.rs::check"]
truth = ["file:sending.json"]
states = "crates/cli-report/src/report/send.rs::State"
variants = ["Pending", "Sent", "Kept"]
terminals = ["Sent", "Kept"]
```

- **Kind**: explicit (enum `State {Pending, Sent, Kept}`) plus `held: Option<Held>` (`Held::RepoChanged {current, refused}`), `attempts`, `next_at` and the gist and issue it made. Added after the audit, when the state inventory test found the file with no machine.
- **Source of truth**: `reports/<id>/sending.json`, one per report, written only by the CLI (`send.rs`, `write_sending`: temporary file and rename) under the report's `flock` (`.sending.lock`). The daemon reads it and never writes it: it runs the CLI.
- **Transitions**: none → `Pending` or `Sent` at the first `alondra report send` (`send_to`); `Pending` → `Sent` when GitHub takes it; `Pending` → `Pending` with `next_at = now + backoff_ms(attempts)` (one minute, doubling up to 30 min) when GitHub answers "later"; `Pending` → `Pending` held (`RepoChanged`, longest backoff) when a daemon retry finds another report repository; `Pending` → `Kept` with `alondra report keep`; a refusal (`Blocked`) leaves it `Pending` with `next_at = i64::MAX`. `Sent` and `Kept` are terminal; sending again a `Sent` report with the same package returns the same issue.
- **Who moves it**: the daemon's `retry_pending` loop (every `EVERY`) runs `alondra report send <id> --retry` for each `Pending` report whose `next_at` passed; a held report has a card (`report_held_card.rs`) whose "Send it" or "Keep it" runs the CLI, and a repository change in the settings retries it once (`nudged`).
- **Restart**: the file is the whole state; a daemon restart reads it again. A crash between GitHub's answer and the rename leaves the previous state, and the next try finds the gist and issue the earlier try left (`deliver` looks first), so no second issue is made.
- **Concurrency**: the CLI's `flock` serializes the user's send and the daemon's retry of one report.

### M-CLIENTS-R15 · TUI search, pages of the ended groups and refused views

```toml state-machine
id = "M-CLIENTS-R15"
code = ["crates/cli-tui/src/tui/search.rs::Search", "crates/cli-tui/src/tui/section_pages.rs::Load", "crates/cli-tui/src/tui/section_pages.rs::Goal", "crates/cli-tui/src/tui/section_pages.rs::Then", "crates/cli-tui/src/tui/failed_views.rs::FailedViews"]
truth = ["memory"]
```

- **Kind**: implicit, in the TUI process (`App.search`, `App.section_pages`, `App.loading_pages`, `App.refused`,
  `App.kept_detail`). The daemon's views are the truth; all of this is a copy or the user's cursor, lost on restart.
- **Search**: closed → open (`/`) → closed (⏎, Esc or leaving the screen). While open, `asked` is the key of what is
  typed (none under three letters), `pending` whether its answer is on its way, `results` the last answer shown. An
  answer to another key than `asked` is dropped. `ask_search` asks again after a change or a reconnection only while
  nothing answers `asked`, no answer is on its way and the key was not refused.
- **Pages** (`Load`, one per group at most): idle → loading a key → next key until its `Goal` (a number of pages, all,
  or a task's row) or no page is left → published in `section_pages`, then `Then` moves the cursor. An answer to
  another key is dropped. A change of the list while loading marks the load `outdated` and the group is read again
  when it ends. Moving the cursor sets `Then::Stay`. A refused page ends the load.
- **Refused views** (`FailedViews`): a key the daemon answered with an error is not asked again on its own. It leaves
  the set when the user asks again (typing, opening the group, moving onto its row, ↓ or G past the last loaded row of
  an open group) or when the connection comes back.
- **Way out**: every request thread sends an answer or an error (25 s limit), so `pending` and `loading_pages` never
  stay set; a refused key leaves by any of the user's gestures above.
- **Concurrency**: only the main thread mutates; requests run in threads (`spawn`) and come back through a channel.

### Findings (Rust part)

#### F-CLIENTS-R1 · The TUI automatic restart throws away answers not yet confirmed
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium. The path is correlated: the TUI only restarts by itself when the daemon has updated, which is exactly when answers fail; releases are frequent · **Overlap**: none in open issues; `git log` of `updated.rs`/`optimistic.rs` shows no later fixes.
**Status**: FIXED in group G9 (issue #526), with the default decision D-R1. Still present on `main` (`e1d5ec2aa`): `busy()` ignores `optimistic` and `Restore` had no answers. `handover` puts every tab's unconfirmed answers in `Restore::unconfirmed`, `take_over` gives them back to the tab of the same Mac, due at once with their `command_id`, and their cards stay out; a manual quit over them asks first (`quits`). Tests (`//crates/cli-tui:cli_tui_test`): `updated::tests::answers_no_mac_confirmed_are_sent_again_by_the_restarted_terminal_with_their_commands` (the restore file goes through JSON, as on disk) and `updated::tests::quitting_with_an_answer_on_its_way_asks_first`. Ablation: with `handover` leaving `unconfirmed` empty the first fails (no answer due in the new process); with `quits` returning true at once the second fails; restored, both pass.
- **Invalid state/transition and broken invariant**: an optimistic answer is retried until the daemon confirms or rejects it, and if it does not arrive in 30 s the card returns with a notice. The restart deletes it without notice.
- **Evidence**:
  1. When an attempt fails (Unsent/Unanswered/Running) only the next one is scheduled: `crates/cli-tui/src/tui.rs::view_action_done`, `crates/cli-tui/src/tui/optimistic.rs::failed` (waits of 1, 2, 4, 8 and then 15 s).
  2. Between attempts there is no request in flight: `actions_out` rises in `post_action` (`crates/cli-tui/src/tui.rs::post_action`, `crates/cli-tui/src/tui/updated.rs::action_sent`) and falls when the response arrives (`crates/cli-tui/src/tui.rs::on_msg`, `crates/cli-tui/src/tui/updated.rs::action_answered`).
  3. `busy()` only looks at `actions_out` and attachments (`crates/cli-tui/src/tui/updated.rs::busy`); it does not look at `optimistic`.
  4. `decide` returns Restart with a newer daemon, the same binary on disk, idle >= 10 s and the 3 s countdown (`crates/cli-tui/src/tui/version_watch.rs::decide`, `IDLE_MS`/`COUNTDOWN_MS` at `crates/cli-tui/src/tui/version_watch.rs::COUNTDOWN_MS`), or when R is pressed (`decide`).
  5. `main_loop` restarts if no tab `holds_restart` (`crates/cli-tui/src/tui.rs::main_loop`), which is `busy || confirming` (`crates/cli-tui/src/tui/updated.rs::holds_restart`).
  6. `Restore` does not carry `optimistic` (`crates/cli-tui/src/tui/restore.rs::Restore`); the new process starts with `Optimistic::default()` (`crates/cli-tui/src/tui.rs::with_target`).
- **Minimal sequence**:
  1. A release ships; the daemon restarts to update (stops answering).
  2. The user answers a card in the TUI at t0: it is hidden and the stamp is shown; the POST fails (Unsent) and is rescheduled at +1 s, then +2, +4, +8 (15 s accumulated) and +15.
  3. The daemon returns at t0+20 s. The feed thread (retries every 1 s) receives the view and `Msg::Service` with the new version; the disk check confirms the version.
  4. Idle since t0 (>10 s), then Countdown, then Restart at about t0+24 s. The next attempt of the answer was due at t0+30 s: `actions_out == 0`, `busy == false`.
  5. `exec` of the new binary: the answer has not been delivered and nobody will resend it.
  - Interleaving: the version timer (`on_timers` to `version_tick`, `crates/cli-tui/src/tui.rs::on_timers`) wins over `tick_answers` of the same command because the retry wait (8-15 s) is longer than the idle plus countdown window after the daemon returns. With R pressed, any wait between attempts is enough.
- **Impact**: the user saw the card disappear with its stamp and believes they answered. In the new process the card comes back without notice; the task stays at "Necesita tu respuesta" (Needs your answer) until they see it. If the first attempt did go out (Unanswered) it may have been applied and nothing happens; if it was Unsent it is lost.
- **Deterministic test and ablation**: in `crates/cli-tui/src/tui/updated.rs` (module `tests`, `app()` at `app`): an `App` with `optimistic.begin(request, Some(key), ...)` plus `optimistic.failed(command, now)`, newer `updated.service`, disk with that version, old `last_key_at` and elapsed countdown; assert `version_decision(now) != Decision::Restart` and `holds_restart()`. Today it gives Restart. Ablation: remove the new condition from `busy`.
- **Expected fix and files**: an unconfirmed answer holds the restart (`busy` counts `optimistic` entries in `Sending`), or `Restore` carries the `Sending` entries (request, target, `began`) and the new process keeps resending them with the same `command_id`. Files: `updated.rs`, `restore.rs`, `optimistic.rs`, `tui.rs` (`restore`).

#### F-CLIENTS-R2 · Direct HTTP route: a refusal from the Mac is read as "cut midway"
**Class**: CONFIRMED (client side) · **Severity**: S3 · **Probability**: low · **Overlap**: none. `git log` shows only #471 (iroh backoff), which does not touch `over_http`.
**Status**: FIXED in group G9 (issue #526), with a different fix from the one expected below. Mapping bare HTTP statuses the iroh way would undo a guarantee `main` keeps on purpose (tests `only_a_sealed_answer_speaks_for_the_mac_over_http`, `a_bare_status_from_a_route_the_mac_already_answered_on_is_no_answer_either`): over HTTP anyone who answers on the Mac's address can send a bare status, while iroh is an authenticated channel. So the Mac now seals to the device every refusal it can prove (`DirectRefusal::Sealed`, `service.rs`): `busy` when the request's signature holds (`busy_proof`, checked only once the permits are gone), `expired` for an envelope the device signed that arrived after its deadline, `idempotency_conflict` and `rejected`; the HTTP status stays the same. The terminal opens a non-200 body as a sealed refusal and reads it through the same `refused` as iroh (`direct_client.rs`): `busy` is `Unsent` (nothing ran), `expired` says the clocks differ, and the route is kept. A bare status and a refusal to an unknown or forged sender stay «no answer», so a terminal the Mac does not know at all still sees «Connecting…». Over iroh, `expired` replaces the `unauthorized` it got before (H-CLIENTS-R4 stays listed for pairing). Tests: `client-transport` `direct_client::iroh_tests::a_refusal_the_mac_sealed_reads_over_http_as_a_refusal`; `daemon-server` `direct::tests::a_refusal_to_a_device_that_proves_who_it_is_is_sealed_to_it_and_to_nobody_else`. Ablation: without the sealed-refusal branch in `over_http` the client test fails (`Unanswered`); with `sealed_refusal` returning `None` the server test fails (bare body); restored, both pass.
- **Invalid state/transition and broken invariant**: `Delivery` must distinguish "did not go out" / "went out without answer" / "the Mac answered". Over iroh it does; over HTTP it does not.
- **Evidence**:
  1. The direct server answers in the clear 503 `busy`, 400 `invalid_envelope`/`rejected`, 421 `wrong_mac`, 401 `unauthorized`, 409 `idempotency_conflict` (`crates/daemon-server/src/direct.rs::request`); 401 comes from an invalid signature or expired envelope (`crates/daemon-server/src/service.rs::handle_direct_inner`, `crates/e2e/src/lib.rs::verify_signature`) and from an unknown sender with no revoked record (`crates/daemon-server/src/service.rs::revoked_refusal`).
  2. Over iroh those cases are translated: `unauthorized` to "ya no acepta este terminal" (no longer accepts this terminal), `wrong_mac` to NotSent, conflict to 409, the rest to `Answered` (`crates/client-transport/src/direct_client.rs::over_iroh`).
  3. Over HTTP: any status other than 200, or an envelope that does not open, does `sent = true; current = None; continue` (`crates/client-transport/src/direct_client.rs::over_http`) and finally `Unanswered` "dejó de responder a mitad de la petición" (stopped answering midway through the request) (`over_http`). `observer.received()` was already called (`over_http`), so the probe says "responds".
- **Minimal sequence** (busy):
  1. The Mac has exhausted its `/direct/request` permits.
  2. The TUI sends an answer over LAN (no iroh open).
  3. 503 gives Unanswered, then `optimistic.failed` and a retry (correct by chance); the CLI says "check before repeating" although nothing ran.
  - Sequence (persistent 401, for example a terminal clock behind by more than the envelope deadline): each request gets 401, then Unanswered. The TUI: `connected = true`, `offline = false` (probe got a response), tab `MacStatus::direct(false, true, None)` = "Conectando…" (Connecting...) (`crates/cli-tui/src/tui.rs::direct`) with no offline band; the home does not load or stays stale; each optimistic answer is retried forever and after 30 s warns "Alondra sigue enviándola" (Alondra keeps sending it) indefinitely.
- **Impact**: contradictory indicators (tab "Conectando…", header without problem, stale content), messages that blame the network, and answers that are never resolved nor rejected.
- **Deterministic test and ablation**: in `direct_client.rs` tests (or `direct_client_iroh_tests.rs`), a test HTTP server at `/direct/request` answering 401 `{"error":"unauthorized"}` with the route as `current`; assert `client::delivery(&err)` is `Answered(..)` (as over iroh), and that 503/421 give `Unsent`. Today it gives `Unanswered`. Ablation: go back to `sent = true` for every status.
- **Expected fix and files**: map direct-server statuses the same way as the iroh branch: 421 tries the next route without marking `sent`; 503 means not executed (retryable, `Unsent`); 401 means `not_accepted`; 400/409 give `Answered` with the detail. File: `crates/client-transport/src/direct_client.rs` (`over_http`).

#### F-CLIENTS-R3 · The TUI accepts an old home that arrives late and overwrites the new one
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low · **Overlap**: #385 (design, requires protection against out-of-order responses), #387 (TUI implementation), #388. The evidence (two producers, `show()`, receiver without guard) is new for them. The criterion is that of #386/#387: a late response never overwrites newer data.
**Status**: FIXED in group G9 (issue #526). Every request for the screen's view, from `load_screen_view` or from the feed thread, takes a ticket from a counter both share (`view_feed::ticket`); `Msg::ViewHome` carries it and the TUI drops an answer, `Ok` or `Err`, to a request older than the newest one it took (`home_ticket`). The variant: an applied answer keeps the last ticket issued when the daemon settled it (`Applied::asked_before`), and a view asked for at or before it cannot bring its card back, also with no view on screen. Tests (`//crates/cli-tui:cli_tui_test`): `views_tests::a_screen_view_asked_for_earlier_never_replaces_a_newer_one_that_arrived_first`, `optimistic::tests::a_view_asked_for_before_the_daemon_confirmed_the_answer_cannot_bring_its_card_back`. Ablation: without the ticket check in `on_msg` the first fails (the answered card is listed again); without `asked_before` in `reconcile` the second fails; restored, both pass.
- **Invalid state/transition and broken invariant**: a late response overwrites newer data.
- **Evidence**:
  1. Two producers of `Msg::ViewHome` for the same key: `load_screen_view` (`crates/cli-tui/src/tui.rs::load_screen_view`, own thread, 25 s deadline) and the feed thread on seeing the key obsolete (`crates/cli-tui/src/tui/view_feed.rs::run`).
  2. `show()` sets `home_view = None` and `screen_view_asked = None` (`crates/cli-tui/src/tui.rs::show`): going Inbox, Tasks, Inbox launches another "home" request even though the previous one is still in flight.
  3. The receiver only filters by key (`crates/cli-tui/src/tui.rs::on_msg`); it compares neither version nor request; it replaces `home_view` and calls `optimistic.reconcile(old version)`, which deletes the `Applied` entries whose stored version does not match (`crates/cli-tui/src/tui/optimistic.rs::reconcile`).
  4. Same with errors: a late `ViewHome(Err)` sets `offline` according to the probe even if the feed just answered (`crates/cli-tui/src/tui.rs::on_msg`).
- **Minimal sequence**:
  1. In Inbox, "home" request H1 (slow, direct Mac over relay).
  2. The user goes to Tasks and back: request H2.
  3. In between, the user answers a card and the daemon applies it.
  4. H2 (rendered later) arrives first, without the card.
  5. H1 (rendered earlier) arrives later: the already answered card returns and `Applied` is deleted.
  - The feed corrects it on the next turn (the old version is published in `open_views`, the daemon marks it obsolete).
  - Variant: when settling an answer with `home_view == None` (after `show()`), `shown = None` (`crates/cli-tui/src/tui.rs::view_action_done`) and the first view to arrive, even one older than the action, brings the card back.
- **Impact**: flicker of old data and of an already answered card; if the user acts on it they get "ya no está disponible" (no longer available).
- **Deterministic test and ablation**: in `crates/cli-tui/src/tui/views_tests.rs`: apply `ViewHome(Ok(v2 without card))` and then `ViewHome(Ok(v1 with card))` from an earlier request; assert the card is not listed. It requires tagging each request (generation per key). Today it is listed. Ablation: remove the generation filter.
- **Expected fix and files**: a generation per view key in `App`; discard responses (Ok and Err) of requests older than the last accepted, or do not relaunch the request if one is already in flight for that key. Files: `tui.rs` (`load_screen_view`, `on_msg`), `view_feed.rs`.

#### F-CLIENTS-R4 · A terminal whose local device was removed stays locked out forever
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low (not a security hole: it closes access too much, it does not open it) · **Overlap**: none.
**Status**: FIXED in group G9 (issue #526), with the default decision D-R3. `LocalRoute::send` treats 401 `"device not paired"` like `"wrong signature"` (`Rejection`, `local.rs`): it pairs again once per process and sends the request again; the TUI shows once «This Mac no longer had this terminal among its devices; it paired again as “Terminal (…)”» (`Transport::local_notice`). With F-SERVER-D4 the Mac no longer lets anyone remove this terminal, so this covers a device removed before that or by hand. Test: `client-transport` `local::signing_tests::a_terminal_whose_device_was_removed_pairs_again_once_and_says_so`, which replaces `an_unpaired_device_is_not_paired_again` (it pinned the old behaviour). Ablation: with `Rejection::of` knowing only `"wrong signature"` the test fails (the request is refused and nothing pairs); restored, it passes.
- **Invalid state/transition and broken invariant**: the local signing pair is repaired by itself only when the daemon rejects it, and only for one rejection reason.
- **Evidence**:
  1. The signed client presents a signature if a pair is saved (`crates/client-transport/src/local.rs::signer`, `225-231`, `237-247`).
  2. With a signature present, the guard does not apply the local bypass (`crates/daemon-server/src/auth.rs::is_local`) and verifies: absent device gives `"device not paired"` (`crates/daemon-server/src/auth.rs::verify_at`, `433`), then 401 (`crates/daemon-server/src/auth.rs::service_public_key`, `488-491`).
  3. The client only repairs on `"wrong signature"` (`crates/client-transport/src/local.rs::send`). `"device not paired"` is returned as is.
  4. The files `tui-device`/`tui-key.pem` remain; each new process loads them (`crates/client-transport/src/local.rs::stored`).
  5. The automatic sweep excludes the own terminal (`crates/daemon-server/src/device_expiry.rs::own_terminal`); the only way is removing it by hand with the device remove command (`crates/cli/src/commands.rs::device_remove`) or the local route `DELETE /devices/{id}` (`crates/daemon-server/src/domain_bootstrap.rs::router`, `792-810`), which lists the terminal in the device list.
- **Minimal sequence**:
  1. The device list shows "Terminal (host)".
  2. The user removes it.
  3. The TUI and every `for_user` command get 401 `device not paired` on each request; the TUI marks `connected=true` (there was a response) and never loads the home; restarting does not help.
- **Impact**: TUI and interactive commands unusable with no hint; it is only fixed by deleting `tui-device` by hand.
- **Deterministic test and ablation**: in `local.rs` `signing_tests`, extend the test `Daemon` (`Daemon`) with a mode that answers 401 `{"error":"device not paired"}` to the saved device; assert that after such a response the `Pairing` pairs again once and the request is repeated successfully. Today it does not repair. Ablation: limit the condition to `"wrong signature"`.
- **Expected fix and files**: treat `"device not paired"` like `"wrong signature"` (repair once per process), or at least delete the saved pair and warn. File: `crates/client-transport/src/local.rs`.

### Hypotheses (Rust part)

#### H-CLIENTS-R1 · Orphan approved device after an aborted terminal pairing
In direct pairing, a transient error in the poll (`crates/client-transport/src/direct_client.rs::wait`, `.call()?`) aborts and discards the keys; in relay pairing the same happens with `relay_call(...)?` (`crates/client-transport/src/client_pair.rs::only_the_pinned_destination_can_approve_this_exact_terminal_invitation`). If the operator approves on the Mac at the same time or afterwards, the Mac stores a device whose keys no longer exist; repeating the Mac-connect command creates another "Terminal (host)". Missing: checking in the daemon that approving registers the device at that moment (not when the terminal collects the approval). S3; it cleans itself with the sweep of unused devices. Fix: retry the poll on network errors until the deadline.

#### H-CLIENTS-R2 · MCP mutation without a card, repeated after a cut, gives a double effect
The `command_id` of non-card calls depends on the call (`crates/cli-mcp/src/mcp.rs::scoped_command_request`, `1873-1883`): repeating the tool after "no se pudo contactar con Alondra" (could not contact Alondra) is another command. The text asks to inspect first (`crates/cli-mcp/src/mcp.rs::explain`). Missing: which types the daemon deduplicates by a semantic key (`create_document`, `revise_document`, `create_task`, `start_task`, `register_pr`...).

#### H-CLIENTS-R3 · Orchestrator `launch`/`send` repeated after an expired deadline
They go through `domain_post` without a `command_id` (`crates/cli-mcp/src/mcp.rs::command_id`); the daemon only deduplicates by operation identity (`crates/daemon-server/src/domain_bootstrap.rs::tracked_tool`), which in Claude is `{instance, JSON-RPC id}`, different on each new call. Missing: checking whether `launch_replacing` prevents a second node for the same task.

#### H-CLIENTS-R4 · Clock skew between terminal and direct Mac
A skew larger than the envelope deadline (10-70 s) rejects everything as `Unauthorized`; over iroh the message says "ya no acepta este terminal; vuelve a emparejar" (no longer accepts this terminal; pair again) (`crates/client-transport/src/direct_client.rs::not_accepted`, `419-423`), and pairing again does not fix it. Missing: confirming how the Mac computes `envelope_now` and whether pairing (120 s) also fails. Since G9 (F-CLIENTS-R2) an envelope the device signed that arrives after its deadline gets a sealed `expired` refusal and the terminal says the clocks differ, over HTTP and iroh; a terminal whose clock is ahead and pairing under skew are untouched, so the hypothesis stays listed.

### Part 2 · Apple apps (iPhone and Mac)

### What is already right

The Apple app is considerably better hardened than the TUI at the points where the Rust part found breakage:
- `FeedSession` already discards out-of-order view responses (owner and lifetime of each load, epoch generation; `apple/Data/Feed/Sources/FeedSession.swift::FeedSession`), so F-CLIENTS-R3 does not reproduce here.
- Each Mac has its own `Connection` (monitor, feed, answer sender, journal), so a late answer from the previous Mac cannot be applied to the new one (M-CLIENTS-A5).
- Account session: two concurrent requests share the same refresh, a network failure does not drop the session, and concurrent rotation cannot close the session (M-CLIENTS-A6, same as M-CLIENTS-R10 in the CLI).
- Direct pairing retries `URLError` until expiry (M-CLIENTS-A7).

### M-CLIENTS-A1 · Single connection state (`ConnectionMachine` / `ConnectionMonitor`)

```toml state-machine
id = "M-CLIENTS-A1"
code = ["apple/Contract/Sources/ConnectionState.swift::ConnectionMachine", "apple/Data/Feed/Sources/ConnectionMonitor.swift::ConnectionMonitor", "apple/Data/Account/Sources/Connection/ConnectionClassifier.swift::ConnectionClassifier"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `apple/Contract/Sources/ConnectionState.swift::state` (state and rules), `apple/Data/Feed/Sources/ConnectionMonitor.swift::state` (actor and `MonitoredOperations` wrapper that feeds every request), `apple/Data/Account/Sources/Connection/ConnectionClassifier.swift::ConnectionClassifier` (error to `ConnectionProblem`).
- **Source of truth**: one `ConnectionMonitor` per `Connection` (one per paired Mac, `apple/Data/Account/Sources/Connection/Connection.swift::Connection`), in memory. **Copies and derivatives**: `AppFeature.State.connection` / `MacAppFeature.State.connection` (copy by subscription, `apple/Features/Sources/Workspace/AppFeature.swift::AppFeature`), environment `connectionState` (`apple/iOS/ViewsShipping/AppScene.swift::body`, `apple/macOS/ViewsShipping/MacServiceRoot.swift::context`), `ConnectionIndicators` (light, line and cover derived together, `apple/Features/Sources/Connection/ConnectionIndicators.swift::cover`), the overlay (`apple/iOS/UI/Sources/Shared/ConnectionOverlay.swift::connectionLostOverlay`), Settings `MacStatus` (`apple/Data/Account/Sources/Composition/AccountSession.swift::AccountSession`, reads `monitor.state`), the `live` flag of the Live Activity (`apple/iOS/ViewsShipping/AppScene.swift::activityCounts`) and the failure report. There is no second connection source in the UI; `NetworkReachability` only enters as an event (`networkLost/networkBack`) or in classification.
- **States**: `connecting`, `connected(route)`, `unreachable(problem)`. Internal counters: `issued` (tickets), `freshFrom` (from which ticket a failure counts), `passingFailures` (consecutive passing failures).
- **Events, guards, effects**:

| From | Event [guard] | To / effect |
|---|---|---|
| any | `answered(route)` (any answer from the Mac, also a 4xx/5xx from the daemon) | `connected(route)`; `freshFrom = issued`, counter to 0 |
| `connected` | `routeChanged(route)` | `connected(route)`; ignored in other states |
| any | `failed(p, ticket)` [`ticket > freshFrom`, `p != deviceStorage`, `p` not passing] | `unreachable(p)` |
| any | `failed(p, ticket)` [passing: `macNotAnswering`, `serverUnreachable`, `accessNotConfirmed`, `unexpected`] | counter +1; at the 3rd, `unreachable(p)` |
| any | `failed` [`ticket <= freshFrom`] | ignored (request started before the last restart) |
| any | `networkLost` | `unreachable(noInternet)`; `freshFrom = issued` |
| not `needsAction` | `networkBack` | `connecting` (if it was not connected); if it came from `unreachable`, the counter stays at 2 |
| `needsAction` (`sessionExpired`, `deviceRevoked`, `removedFromWeb`, `signOutIncomplete`, `localNetworkDenied`) | `networkBack` | ignored |
| any | `retrying` (user retry, network change, return to foreground) | like `networkBack` but without the `needsAction` guard |

- **Rejected**: old failures (ticket) and `deviceStorage` are silently ignored. There is no terminal: `answered` leaves any problem, also `deviceRevoked`/`sessionExpired` (correct: if the Mac answers sealed, the connection lives).
- **Invariants**: "a request that started before the last answer cannot say the Mac left" (ticket, enforced). "Every indicator derives from this state" (assumed by convention: `ConnectionIndicators` and the environment; the default environment value is `connected(.irohRelay)`, `apple/Features/Sources/Connection/ConnectionIndicators.swift::connectionState`, so a view outside the root looks connected).
- **Persistence and restart**: none; each start begins in `connecting`.
- **Concurrency**: actor; `begin()` and `handle` in order of arrival at the actor. `MonitoredOperations.observe` takes the ticket before the request (`apple/Data/Feed/Sources/ConnectionMonitor.swift::MonitoredOperations`).

### M-CLIENTS-A2 · Answer delivery (`ViewActionSender` and intent store)

```toml state-machine
id = "M-CLIENTS-A2"
code = ["apple/Data/Feed/Sources/ViewTransport.swift::ViewActionSender", "apple/Data/Feed/Sources/ViewActionIntentStore.swift::ViewActionIntentStore", "apple/Data/Feed/Sources/ActionIntentDatabase.swift::ActionIntentDatabase"]
truth = ["memory"]
```

- **Kind**: composite. **Defined in**: memory: `pending: [commandId: Pending]`, `deliveries: [nonce: Task]`, `activeEpoch`, `journalEpoch/journalDescriptor`, withdrawal (`apple/Data/Feed/Sources/ViewTransport.swift::Pending`). Disk: `ViewActionIntentStore` / `ActionIntentDatabase` encrypted per pairing (`apple/Data/Account/Sources/Connection/Connection.swift::Connection`; `apple/Data/Feed/Sources/ActionIntentDatabase.swift`, `ViewActionIntentStore.swift`) with per-record states (created/pending/completed/acknowledged). An unreadable store is deleted, since an answer in it may carry a key no Mac confirmed; only the list of the cards its answers took stays in `set-aside/`, for the notice, the newest three, and opening a store strips anything else an earlier version left there (`ActionIntentQuarantine.swift`). No backup takes the store's folder (`ViewActionIntentStore.excludeFromBackups`). Plus the sealed-envelope journal per Mac (`EnvelopeJournal`, `apple/Data/Account/Sources/Connection/Connection.swift::Connection`).
- **Copies and derivatives**: the daemon keeps a receipt per `command_id` and a journal of actions numbered by generation (`ActionOperationID`). Derived: `UndeliveredCards` (cards with an unconfirmed answer in the active epoch, `apple/Data/Feed/Sources/UndeliveredCards.swift::UndeliveredCards`, `apple/Data/Feed/Sources/ViewTransport.swift::recover`), which reads the queue to hide them after a relaunch.
- **States** per answer: prepared (numbered with the Mac journal generation, `prepare`, `prepare`), then delivering (`keepDelivering`, loop with a 1...60 s pause or wake by `retryNow`, `keepDelivering`), then applied (`applied`: complete on disk and leaves `pending`, `drainRetirement`) | discarded (final error or epoch change, `discard`, `unresolvedRequests`) | re-issued with a new id if the seal expired and the Mac says it never finished it (`recoverOrResend`, `discard`).
- **Entries**: `prepare` + `deliver` (screens), `send` (legacy), `sendNow` (notification button: one attempt; if it does not arrive, leaves it in `pending` and raises `AnswerKeptForLater`, `sendNow`), `resumeDeliveries(epoch)` (relaunches those of that epoch, `resumeDeliveries`), `reconcilePending(epoch)` (asks the Mac about the pending ones, `reconcilePending`), `retryNow` (wakes the running deliveries, `retryNow`), `stop`.
- **Guards**: same intent gives the same `command_id` (`reserve`, `sameIntent`); one delivery per nonce (`startDelivery`, `startDelivery`); epoch different from the active one gives discard (`keepDelivering`).
- **Persistence and restart**: intents survive relaunch and return to `pending` in `init` (`journalDescriptor`); they are relaunched only from `resumeDeliveries`, which the feed reconciliation calls (`apple/Data/Account/Sources/Connection/Connection.swift::Connection`, `apple/Data/Feed/Sources/FeedSession.swift::FeedSession`). Idempotency at the daemon by `command_id`/operation number.
- **Concurrency**: actor; deliveries are child `Task`s that return to the actor at each step.

### M-CLIENTS-A3 · Optimistic queue UI (`Optimistic` and `TriageFeature`, and `MacPresentationFeature`)

```toml state-machine
id = "M-CLIENTS-A3"
code = ["apple/Features/Sources/Triage/TriageFeature.swift::TriageFeature", "apple/Features/Sources/Workspace/MacPresentationFeature.swift::MacPresentationFeature", "apple/Data/Feed/Sources/UndeliveredCards.swift::UndeliveredCards"]
truth = ["memory"]
```

- **Kind**: explicit (`apple/Features/Sources/Shared/Optimistic.swift::Optimistic`), used by `apple/Features/Sources/Triage/TriageFeature.swift` (iPhone) and by the Mac presentation.
- **Source of truth**: TCA state in memory per screen. It relies on `UndeliveredCards` (M-CLIENTS-A2) to survive a relaunch.
- **States** per card: `sending[nonce] = {target, epoch}` (hidden), `overdue` (30 s without confirmation: visible again, delivery continues), `applied[id] = {version, epoch}` (hidden until a view of another version arrives), and in the queue `answered` (applied, hidden until a view does not list it or 120 s pass, `apple/Features/Sources/Triage/TriageFeature.swift::TriageFeature`).
- **Main transitions**:

| From | Event | To / effect |
|---|---|---|
| none | `.sending(req)` of the card [`resolvesItsCard`] | `sending`; 30 s timer (`body`) |
| sending | 30 s (`answerOverdue`) | `overdue`; the card returns to the front with a notice (`body`) |
| sending/overdue | `.settled(applied: true)` | `applied` + `answered`; the queue is requested (`settle`) |
| sending | `.settled(applied: false)` / `handOffUndelivered` | `hold` (hidden until the next new view) and the queue is requested (`settle`) |
| overdue | `.settled(applied: false)` | stays visible where it is |
| applied | view with another version or epoch (`reconcile`) | deleted; the daemon wins (`apple/Features/Sources/Shared/Optimistic.swift::reconcile`) |
| sending | view of another epoch | deleted (`apple/Features/Sources/Shared/Optimistic.swift::reconcile`) |
| applied | daemon `.ask` response (asks again) | `release`: returns to the front (`apple/Features/Sources/Shared/Optimistic.swift`) |

- **Terminals**: deleted. Invariant: every `sending` entry receives a `settled` or the epoch changes; since G10 a request that could not be prepared also emits `.settled(applied: false)` (F-CLIENTS-A5).
- **Other screens** (since G10): Tasks, the task detail and Scheduled tasks use the same `Optimistic` with a 30-second confirmation timer per sent action (`actionOverdue`): on expiry the row or button shows again with a toast that says why from the connection state (`LateNotice`) while delivery goes on (F-CLIENTS-A2).
- **Persistence and restart**: no; after a relaunch the hiding comes from `undelivered` (from disk).

### M-CLIENTS-A4 · State of an on-screen action (`ActionFeature`)

```toml state-machine
id = "M-CLIENTS-A4"
code = ["apple/Features/Sources/ViewsUI/ActionFeature.swift::ActionFeature"]
truth = ["memory"]
```

- **Kind**: implicit (flags): `pending`, `inFlight`, `stamp`, `stalled`, `unsure`, `error`, `changed`, `confirmation`, `pendingAttachmentSubmit` (`apple/Features/Sources/ViewsUI/ActionFeature.swift::pendingAttachmentSubmit`).
- **Effective states**: idle; confirming; waiting for attachments; preparing (`inFlight && stamp == nil`); sent (`inFlight && stamp != nil`); stalled (`stalled`, at 10 s, `apple/Data/Feed/Sources/ViewsClient.swift::ViewsClient`); answered (success with stamp, `changed` or `error`); doubtful (`unsure`: the same command is reused if repeated identically, `apple/Data/Feed/Sources/ViewsClient.swift`).
- **Guards**: `present` does not overwrite a preparation in progress (`apple/Data/Feed/Sources/ViewsClient.swift`); `prepared`/`answered`/`undelivered` only apply if the epoch and `commandId` match `pending` (`apple/Data/Feed/Sources/ViewsClient.swift`); changing epoch clears everything (`didSet`, `apple/Data/Feed/Sources/ViewsClient.swift`).
- **Effects**: `prepare` then `deliver` with `.cancellable(DeliveryID)`; the real delivery continues in the sender even if the screen goes away (`deliver` launches an unstructured `Task`, `apple/Data/Feed/Sources/ViewsClient.swift`).

### M-CLIENTS-A5 · Paired Macs and selected Mac (`AccountSession` and `ApprovedSessionRegistry`)

```toml state-machine
id = "M-CLIENTS-A5"
code = ["apple/Data/Account/Sources/Composition/AccountSession.swift::AccountSession", "apple/Data/Pairing/Sources/ApprovedSessionRegistry.swift::ApprovedSessionRegistry"]
truth = ["memory"]
```

- **Kind**: composite. **Defined in**: `apple/Data/Account/Sources/Composition/AccountSession.swift` (`generation`, `selection`, `services`, `macs`, `choiceIDs`, `restoreTask`, `attempt`), `apple/Data/Pairing/Sources/ApprovedSessionRegistry.swift` (one live `Connection` per approved pairing and the selected one), pairings in the keychain (`PairingStore.swift`, `PairingCollection.swift`).
- **Source of truth**: keychain (collection and selection) plus the in-memory registry. **Copies and derivatives**: `services` published to the UI (`publishChoices`, `apple/Data/Pairing/Sources/PairingCollection.swift`); the scene is rebuilt by `Connection` identity (`apple/iOS/ViewsShipping/AppScene.swift::AppScene`, `.id(ObjectIdentifier(services))`).
- **Mac switch** (`selectMac`, `apple/iOS/ViewsShipping/AppScene.swift`): one selection at a time (`selection`); it checks that the stored keys match, does a signed round trip to the target Mac (`checkSettingsConnection`), persists the preference and calls `registry.select`; if something fails after persisting, it restores the live selection. `generation` invalidates everything started before a `login`/`logout`/`cancel`.
- **Isolation between Macs**: each `Connection` has its own monitor, feed, sender and intents scoped by `server/mac + device + credential revision` (`apple/Data/Account/Sources/Connection/Connection.swift::Connection`). The TCA store and the `ViewsClient` are created per scene, bound to that `Connection` (`apple/iOS/ViewsShipping/AppScene.swift::connect`), so a late answer from the previous Mac only reaches the old store, which is discarded. No finding on this point.
- All connections stay alive in the background (`goLive` opens the iroh connection of all, `apple/iOS/ViewsShipping/AppScene.swift`); only the selected one has a feed (there is no other `viewsFeed` subscription).

### M-CLIENTS-A6 · Account session and token refresh (`AuthSession`)

```toml state-machine
id = "M-CLIENTS-A6"
code = ["apple/Data/Account/Sources/Auth/AuthSession.swift::AuthSession", "apple/Data/Account/Sources/Auth/RefreshCredential.swift::RefreshCredential"]
truth = ["memory"]
```

- **Kind**: explicit. **Defined in**: `apple/Data/Account/Sources/Auth/AuthSession.swift`. State in the keychain: `RefreshCredential{token, status: active | pendingRevocation | rotationUncertain | rejected}`; memory: `accessToken`, `expiresAt`, `refreshTask` (single flight), mutation lock (`reserveMutation`), `epoch`, `transitions`, `sessionSuspended`, `unpersistedCredential`.
- **Refresh** (`refresh`, `refresh`): marks `rotationUncertain` on disk before sending; `invalid_grant` ends the session (`sessionLost`, `endRejectedSession`); another OAuth error goes back to `active`; a network failure without sending goes back to `active`; a lost response stays `rotationUncertain` and, with `refreshReplay = predecessorStaysValid` (`apple/Data/Account/Sources/Auth/OIDCConfiguration.swift::OIDCConfiguration`), the next attempt repeats the stored token. One refresh at a time (`refreshTask` plus lock). 401/403 from userinfo or the relay: a refresh is forced at most once a minute and the session is kept (`apple/Data/Account/Sources/Auth/OIDCConfiguration.swift`).
- **Classification**: `AuthError.rotationUncertain`/`pendingRevocation`/`noSession` give `sessionExpired` (asks to sign in), `oauth invalid_grant` gives `sessionExpired`; the rest are `accessNotConfirmed`/`serverUnreachable`/`unexpected` (passing) (`apple/Data/Account/Sources/Connection/ConnectionClassifier.swift::ConnectionClassifier`). With the production configuration, `rotationUncertain` is never thrown (`activeCredential`, `apple/Data/Account/Sources/Connection/ConnectionClassifier.swift`).

### M-CLIENTS-A7 · Pairing (QR through relay and direct on the local network)

```toml state-machine
id = "M-CLIENTS-A7"
code = ["apple/Data/Pairing/Sources/PairingClient.swift::PairingClient", "apple/Data/Pairing/Sources/Direct/DirectPairingClient.swift::DirectPairingClient"]
truth = ["memory"]
```

- **QR through relay**: `PairingClient` (`apple/Data/Pairing/Sources/PairingClient.swift`) with `attempts[UUID]` in memory: candidate sent (202), approval poll (204, and since G10 also 401, 408, 429, 5xx, a `URLError` other than cancelled, `admissionFull` or a 5xx bootstrap: wait 2 s and ask again; 200 verifies the signed proof and saves in the keychain; 404 or the QR's expiry: expired; other is an error), then saved (replaces the local pairing of the same Mac and selects it). The attempt keeps a token function (`PairingAuthorization.bearer`, the account's `bearerToken()`) and reports a refused token (`refused`, `accessTokenRefused(ifMatches:)`), so a token that expires while the owner types the code is renewed. Orchestrated by `AccountSession.begin/approve` with `PairingAttemptLease` (one attempt per scope), `generation` and the expected session. See F-CLIENTS-A3.

- **Direct**: `DirectPairingClient` (`apple/Data/Pairing/Sources/Direct/DirectPairingClient.swift::DirectPairingClient`): hello, sealed open plus commitment, reveal, poll (retries `URLError` until expiry, unlike QR), verification of the signed approval against the transcript, then save. No findings.
- **Save**: `KeychainApprovedPairingStore` with collection and selection; changes with atomic `modify`.

### M-CLIENTS-A8 · Live Activity

```toml state-machine
id = "M-CLIENTS-A8"
code = ["apple/Data/LiveActivity/Sources/LiveActivityController.swift::LiveActivityController", "apple/Data/LiveActivity/Sources/ActivityRegistrar.swift::ActivityRegistrar"]
truth = ["memory"]
```

- **Defined in**: `LiveActivityController` (`apple/Data/LiveActivity/Sources/LiveActivityController.swift`).
- **State**: per Mac `{counts, live, heardAt, zeroSince}`; `knowsMacs`, `foreground`, `published`; serial `apply` queue (`tail`). Starts only in foreground with something pending; 15 min grace after reaching zero; expires at 30 min. Source: what the app loaded plus the sealed relay envelopes it reads from the activity itself. Since G10 a report from one Mac marks every other Mac not live: the app follows one Mac at a time, so the previous one keeps the time it was last loaded and a newer sealed report wins. Token registration at the relay: `ActivityRegistrar`. See F-CLIENTS-A4.

### M-CLIENTS-A9 · Notifications and push linking

```toml state-machine
id = "M-CLIENTS-A9"
code = ["apple/iOS/ViewsShipping/NotificationRuntime.swift::NotificationRuntime", "apple/Data/Notifications/Sources/Unregistration/PushUnregistrationLedger.swift::PushUnregistrationLedger"]
truth = ["memory"]
```

- **Defined in**: `NotificationRuntime.prepare` (`apple/iOS/ViewsShipping/NotificationRuntime.swift::prepare`): for each pairing with relay, one link, one decryption context and one `NotificationClient`; they are published together in a single main-thread commit with `generation`. `deactivate` clears keychain and notifications; pending unregistrations go to a ledger on disk (`PushUnregistrationLedger`). Notification buttons answer through `sendNow` (M-CLIENTS-A2, F-CLIENTS-A1); an answer kept for later starts its own background delivery, and a push wakes every paired Mac's sender (`AccountSession.macReached`) since G10. A normal tap selects the Mac of the push.


### M-CLIENTS-A10 · View loads and feed (`FeedSession`)

```toml state-machine
id = "M-CLIENTS-A10"
code = ["apple/Data/Feed/Sources/FeedSession.swift::FeedSession"]
truth = ["memory"]
```

- **Defined in**: `apple/Data/Feed/Sources/FeedSession.swift`. Per key, `loadOwners`/`loadLifetimes`/`inFlightLoads` with shared waits; `epochGeneration` invalidates loads of a previous epoch; the feed (`runFeed`) keeps cursor and versions; `reconnect()` restarts capabilities and the poll; `scheduleRecovery` reconciles actions by (generation, epoch). Interactive priority over background (4 at a time, 3 in background).
- **Rejected**: a response from a load that no longer owns the key is discarded or merged; one from another epoch is rejected. There is no on-disk home cache: covered by #386.

### Findings (Apple part)

#### F-CLIENTS-A1 · A notification answer that did not reach the Mac only goes out when that Mac's feed reconciles; with several Macs, the one for a non-selected Mac waits until the user switches to it
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: low (two or more Macs, notification button, Mac unreachable at that moment) · **Overlap**: none in the open issues nor the plans of related work. `git log` of `ViewTransport.swift` shows no changes on this path.
**Status**: FIXED in group G10 (issue #527). An answer `sendNow` keeps for later starts its own background delivery at once (`startDelivery(_, failedSince:)` in `ViewTransport.swift`): it waits its turn and goes when anything wakes it (`retryNow`, a push, the network), with no screen or feed of that Mac open. A push wakes every paired Mac's sender (`AccountSession.macReached`, wired in `AppScene`), because the push callback does not say which Mac sent it. Test: `AlondraFeedTests` `NotificationAnswerTests.aKeptAnswerGoesOnceItsMacAnswersWithoutAnyScreenOfThatMac` (no `resumeDeliveries`, a retry policy that only wakes on `retryNow`). Ablation: without the `startDelivery` call in `sendNow` the test fails (`mac.runs` empty, the answer still unresolved); restored, it passes.
- **Invalid state/transition and broken invariant**: "an answer saved for later goes out by itself as soon as the Mac answers" (contract of `sendNow`, `apple/Data/Feed/Sources/ViewTransport.swift::sendNow`; user notice "Your answer will be sent when you open Alondra", `apple/iOS/ViewsShipping/PushNotifications.swift::reportNoLongerPending`) and "something arrived from the Mac: what this device owes it goes out now" (`Connection.macReached`, `apple/Data/Account/Sources/Connection/Connection.swift::macReached`).
- **Evidence**:
  1. A notification button goes to the client of its own pairing (`NotificationRoutingCoordinator.submit`, `apple/Data/Notifications/Sources/NotificationRoutingCoordinator.swift::submit`), that is, to the `ViewActionSender` of that Mac (`Connection.notificationClient`, `apple/Data/Account/Sources/Connection/Connection.swift::notificationClient`, `sendNow`).
  2. `sendNow` makes a single attempt; if it fails with a retryable error it puts the answer in `pending` and on disk and raises `AnswerKeptForLater` without starting any delivery (`apple/Data/Feed/Sources/ViewTransport.swift::sendNow`). The app shows "Couldn't reach your Mac ... will be sent when you open Alondra" (`apple/iOS/ViewsShipping/PushNotifications.swift::send`, `apple/iOS/ViewsShipping/PushNotifications.swift::reportNoLongerPending`).
  3. An answer in `pending` is only started by `startDelivery`, which `deliver` (screens) and `resumeDeliveries` call (`apple/Data/Feed/Sources/ViewTransport.swift::deliver`, `apple/Data/Feed/Sources/ViewTransport.swift::resumeDeliveries`). `retryNow` only wakes deliveries already running (`retryNow`, `pause` at `pause`); `macReached` and `networkChanged` only call `retryNow` (`apple/Data/Account/Sources/Connection/Connection.swift::networkChanged`, `apple/Data/Account/Sources/Connection/Connection.swift::macReached`).
  4. `resumeDeliveries` is only called by the feed reconciliation of that connection (`apple/Data/Account/Sources/Connection/Connection.swift::Connection`), which `FeedSession` launches when loading a view or in the feed loop (`scheduleRecovery`, `apple/Data/Feed/Sources/FeedSession.swift::scheduleRecovery`, which requires `dataEpoch`, known only after a load).
  5. Only the selected connection has screens and therefore loads and feed: the store and `ViewsClient` are created for `owner.services` (`apple/iOS/ViewsShipping/AppScene.swift::owner`, `apple/iOS/ViewsShipping/AppScene.swift::connect`); there is no other consumer of `viewsFeed` on iOS except Settings of the selected one (`apple/iOS/ViewsShipping/SettingsScene.swift::connect`). The other connections stay alive (`AccountSession.goLive`, `apple/Data/Account/Sources/Composition/AccountSession.swift::AccountSession`) but without a feed.
  6. `macReached` is installed with the selected connection (`apple/iOS/ViewsShipping/AppScene.swift::body`), so a push from Mac B wakes the deliveries of Mac A.
- **Minimal sequence**:
  1. iPhone with Macs A (selected) and B paired by account. A notification from B with buttons arrives.
  2. B does not answer at that moment (asleep, network). The user taps "Approve" in the notification: `sendNow` fails, the answer stays in B's `pending`; the notification says it will go out when Alondra is opened.
  3. B comes back and sends another push (or the user opens Alondra): A's feed reconciles and `macReached` wakes A.
  4. B's answer does not go out. It would only go out if the user selects B in Settings (then B's feed starts, reconciles and calls `resumeDeliveries`).
- **Impact**: B's task stays at "Necesita tu respuesta" (Needs your answer) and the user does not know (they think they answered and that it went out on opening the app); B may notify the same card again, and if the user answers something else from elsewhere, switching to B sends the old answer (the daemon rejects it by revision if the card changed).
- **Deterministic test and ablation**: in `apple/Data/Feed/Tests/NotificationAnswerTests.swift`, with the existing `DistantMac`: `sendNow` gives `AnswerKeptForLater`; `mac.comeIntoReach()`; `await sender.retryNow()` (what `macReached` does); `await sender.drainDeliveries()`; assert `mac.runs == [kept.commandId: 1]`. Today `runs` stays empty (there is no delivery to wake). For the multi-Mac part, a `Connection`/`AccountSession` test with two test pairings and a double transport: answer kept in B, scene `macReached`, assert that B delivers it without being selected. Ablation: remove the fix (that `sendNow`/`retryNow` starts pending deliveries).
- **Expected fix and files**: a saved answer starts its own background delivery (`startDelivery` when saving it in `sendNow`, or `retryNow` starts the `pending` ones of the known epoch that have no delivery), and `macReached` is called on the connection of the Mac that sent the push (or on all). Files: `ViewTransport.swift`, `Connection.swift`, `NotificationRuntime.swift`/`AppScene.swift`.

#### F-CLIENTS-A2 · In Tasks and in the task detail (iPhone) the optimistic action has no notice at 30 s: withdrawing a request, deleting Completed or cancelling/pausing a task stays hidden while the Mac does not confirm
**Class**: CONFIRMED · **Severity**: S2 · **Probability**: medium (any such action with the Mac not answering; frequent on iPhone) · **Overlap**: none; `git log` of both files shows no changes to this logic since `Optimistic` was added.
**Status**: FIXED in group G10 (issue #527). `TasksFeature`, `TaskDetailFeature` and `SchedulesFeature` start `Optimistic.confirmation` (30 s on the `continuousClock`) when an action is sent; on expiry `actionOverdue` calls `expire`, so the row or button shows again, and the toast says what has not reached the Mac and why, from the app's connection state (`LateNotice`, the user's decision of 24 Nov 2026: «No internet: still sending “Cancel Task”.»; es: «Sin internet: se sigue enviando «Cancelar tarea».»); the delivery goes on, and a late confirmation hides it again. The iPhone card queue uses the same notice. Each failed try logs its cause in the app log. Tests for the cause: `LateNoticeTests` (each connection state). Ablation: with `LateNotice.message` ignoring the connection, `LateNoticeTests.testAnUnreachableMacSaysWhyFirstAndThatItKeepsSending`, `testAConnectionStillStartingSaysSo` and the Tasks withdraw test fail; restored, they pass. `settle` cancels the timer. Tests: `AlondraFeaturesTests` `TasksFeatureTests.testAWithdrawTheMacNeverConfirmsShowsTheRequestAgainWithANoticeAfterTheTimeout`, `testAWithdrawTheMacConfirmsInTimeNeverComesBack`, `TaskDetailTests.testACancelTheMacNeverConfirmsShowsItsButtonAgainWithANoticeAfterTheTimeout` (`TestClock`, a `perform` held by a `Gate`); captures `TasksSnapshotTests.test_taskDetail_anUnconfirmedCancelShowsItsButtonAgainAndTheToastSaysWhich` in light and dark, English and Spanish. Ablation: with `Optimistic.confirmation` returning `.none` both «never confirms» tests fail (no `actionOverdue` arrives); restored, they pass.
- **Invalid state/transition and broken invariant**: optimistic UI rule "silent retries, and the interaction returns with a notice after 30 s". The queue (`TriageFeature.confirmationTimer`, `apple/Features/Sources/Triage/TriageFeature.swift::confirmationTimer`) and the Mac (`apple/Features/Sources/Workspace/MacPresentationFeature.swift::confirmationTimer`) comply; Tasks and the task detail do not.
- **Evidence**:
  1. `TasksFeature` hides what was sent (`board` = `TasksBoard(...).hiding(optimistic)`, `apple/Features/Sources/Tasks/TasksFeature.swift::board`; `TasksBoard.hiding`, `apple/Features/Sources/Tasks/TasksBoard.swift::hiding`: the withdrawn request and the delete-Completed button disappear). `TaskDetailView` hides the sent task buttons (interrupt, resume, relaunch, pause, model, cancel, reopen) and shows the chosen priority (`apple/iOS/UI/Sources/Tasks/TaskDetailView.swift::TaskDetailView`).
  2. They enter `sending` on prepare (`.actions(.sent)` to `begin`, `apple/Features/Sources/Tasks/TasksFeature.swift::TasksFeature`, `apple/Features/Sources/TaskDetail/TaskDetailFeature.swift::TaskDetailFeature`) and only leave with `.settled` (`apple/Features/Sources/Tasks/TasksFeature.swift::TasksFeature`, `apple/Features/Sources/TaskDetail/TaskDetailFeature.swift::TaskDetailFeature`). Neither has a timer nor `expire` (only `Optimistic.swift` has `expire`; its only users are the queue and the Mac).
  3. `.settled` arrives when `viewsClient.perform` ends (`apple/Features/Sources/ViewsUI/ActionFeature.swift::deliver`), which is `ViewActionSender.deliver`: it retries endlessly while the error is retryable and only throws on a final error (`apple/Data/Feed/Sources/ViewTransport.swift::deliver`, `apple/Data/Feed/Sources/ViewTransport.swift::ViewActionSender`).
  4. Incoming views do not release it: `reconcile(version, dataEpoch)` only filters `sending` by epoch (`apple/Features/Sources/Shared/Optimistic.swift::reconcile`).
  5. On iPhone neither `TasksView` nor `TaskDetailView` shows `StallNoticeView` (only `ActionInputView` and the Mac use it), so the "Couldn't send · Retrying..." at 10 s does not appear either.
- **Minimal sequence**:
  1. iPhone with the home and Tasks loaded; the Mac goes to sleep (or the relay cannot reach it).
  2. In Tasks, the user withdraws a request: the row disappears at once.
  3. Minutes pass: the row stays hidden, with no notice; delivery retries silently.
  4. The user closes the app: on return the request reappears with no explanation (`Optimistic` lived only in memory; the answer is still in `pending` and goes out when the feed reconciles).
  - Same with "Cancel" in a task detail: the button disappears and the task keeps working on the Mac.
- **Impact**: the user believes the task was cancelled or the request withdrawn when the Mac does not even know; in the cancel case the task keeps spending. If the Mac finally rejects it, the row returns with no visible notice except the toast.
- **Deterministic test and ablation**: a TCA reducer test (`TestStore`) of `TasksFeature` and `TaskDetailFeature` with `continuousClock = TestClock` and a `viewsClient.perform` that never returns: send `.perform(withdraw)`, advance the clock `Optimistic.confirmationTimeout`; assert the row returns (`board` lists it) and a notice is emitted (`.delegate(.failed(Optimistic.notConfirmed(...)))` or equivalent). Today there is no action to receive and the row stays hidden. Ablation: remove the new timer.
- **Expected fix and files**: the same pattern as the queue: a confirmation timer per target on `begin`, `expire` on expiry with a notice, and cancel the timer in `settle`. Better still, move the timer to a common reducer that wraps `Optimistic` so no screen forgets it. Files: `TasksFeature.swift`, `TaskDetailFeature.swift` (and review the other screens that call `optimistic.begin`).

#### F-CLIENTS-A3 · QR pairing fails halfway if the access token expires or there is a cut while waiting for the Mac's approval; the Mac can be left with a device without keys
**Class**: CONFIRMED on the phone side; the orphan device on the Mac is also confirmed by reading the CLI · **Severity**: S2 (pairing that fails for no real reason; recovered with a new QR; fails closed: the phone keys are discarded and nobody can use the orphan device) · **Probability**: medium (the token may have only about 30 s of life at the start; the user takes longer than that to type the code on the Mac) · **Overlap**: same pattern as H-CLIENTS-R1 (terminal pairing) in the Rust part; here with a new, deterministic cause (fixed token). No open issue.
**Status**: FIXED in group G10 (issue #527). `PairingAuthorization` holds a token function and a refusal callback instead of one token; `AccountSession.begin` passes the account's `bearerToken()` and `accessTokenRefused(ifMatches:)`, so the relay transport renews a refused or expiring token. `waitForApproval` waits `pollInterval` (2 s, injectable `sleep`) and asks again after a 401, 408, 429, 5xx, a `URLError` other than cancelled, `admissionFull` or a 5xx bootstrap, until the QR expires (`expired`). Tests: `AlondraPairingTests` `anAccessTokenThatExpiresWhileTheOwnerTypesTheCodeIsRenewedAndThePairingIsSaved` (the relay double answers 401 to the first token after 60 s and approves at 90 s), `aCutWhileWaitingForTheMacsApprovalIsAskedAgainInsteadOfGivingUp`, `aRelayThatKeepsRefusingStopsWhenTheQRExpires`, with an injected clock moved only by the poll's waits. Ablation: with the poll back to `204` only and no catch, the three tests fail (`unexpectedStatus(401)`, `URLError -1005`); restored, they pass. The orphan device on the Mac (evidence 5) no longer arises from these causes; a phone that is closed while waiting still leaves one until the sweep of unused devices, which is unchanged.
- **Invalid state/transition and broken invariant**: "a pairing ends approved and saved on both sides, or on neither"; and the account rule "a network or token failure never asks to start over".
- **Evidence**:
  1. `AccountSession.begin` takes a `bearerToken()` (`apple/Data/Account/Sources/Composition/AccountSession.swift::begin`) that may have only a little over 30 s of life (`AuthSession.bearerToken` returns the cached token if more than 30 s remain, `apple/Data/Account/Sources/Auth/AuthSession.swift::bearerToken`), and fixes it in the attempt (`PairingAuthorization`, which `PairingClient.connection` uses as `bearer: { authorization.bearerToken }`, `apple/Data/Pairing/Sources/PairingClient.swift::connection`).
  2. `waitForApproval` polls every 2 s until the QR expires (up to 10 min, `apple/Data/Pairing/Sources/PairingClient.swift::PairingClient`, `apple/Data/Pairing/Sources/PairingClient.swift::waitForApproval`) with that fixed token. The relay validates the JWT `exp` on each poll (`authenticate_pairing_candidate` to `verify_jwt`, `crates/relay/src/auth.rs::authenticate_pairing_candidate`; `c.exp <= now_s` gives an error, `crates/relay/src/jwt.rs::subject`) and answers 401.
  3. `RelayTransport` returns that 401 as is (it only retries `relay_epoch_changed`, `apple/Data/Transport/Sources/Internal/RelayTransport.swift::RelayTransport`; the default `bearerRefused` does nothing); `waitForApproval` turns it into `unexpectedStatus(401)` (`apple/Data/Pairing/Sources/PairingClient.swift::waitForApproval`). The same for a passing `URLError` or a relay 5xx: they leave the loop with `throw`.
  4. `AccountSession.approve` discards the attempt on any error (`pairing.discard`, `apple/Data/Account/Sources/Composition/AccountSession.swift::approve`): the phone's private keys are lost.
  5. On the Mac, approving the candidate adds the device to `service.toml` and registers it in the relay before publishing the approval (`complete_pending`, `crates/cli/src/service_pair.rs::complete_pending`), so if the owner approves after the phone gave up, a device whose key pair no longer exists remains.
- **Minimal sequence**:
  1. The user scans the QR when the token has 60 s left.
  2. The phone shows the comparison code.
  3. The user goes to the Mac, opens the terminal and types the code at 90 s.
  4. At 60 s the poll already received 401: the phone says it could not pair.
  5. The Mac approves: "iPhone de ..." appears in the device list of the Mac and the relay, but that phone does not exist. The user repeats with a new QR and a second device remains.
- **Impact**: failed pairing for no reason, orphan device visible on the Mac until the sweep of unused devices removes it.
- **Deterministic test and ablation**: a `PairingClient` test with a double `HTTPTransport` and an injected clock (`now`): the relay double answers 204 while `now < exp` of the token and 401 afterwards; advance the clock past `exp` before the approval and then answer 200 with a valid proof. Today `waitForApproval` throws `unexpectedStatus(401)`; the right behavior is to renew the token (ask `AuthSession` for a new one) and continue. Another case: a `URLError(.networkConnectionLost)` in a poll must retry until QR expiry, not abort. Ablation: go back to the fixed `bearer` / the `throw`.
- **Expected fix and files**: the attempt stores a token function (`{ try await auth.bearerToken() }`, with `bearerRefusedForToken` to force renewal after a 401), and passing poll errors wait and retry until `expiresAtMs`. Files: `PairingClient.swift`, `PairingModels.swift` (`PairingAuthorization`, if its shape changes), `AccountSession.swift` (`begin`/`approve`).

#### F-CLIENTS-A4 · After switching Mac, the Live Activity keeps showing the previous Mac's frozen numbers as "just measured" and covers the sealed reports the relay brings from it
**Class**: CONFIRMED · **Severity**: S2 (wrong visible state on the lock screen; it can also prevent the activity from ending, or end it while the other Mac is still busy) · **Probability**: medium for anyone with two Macs (any Mac switch leaves the previous one frozen until the app is killed) · **Overlap**: none (Live Activity is not in the plans of related work nor in open issues). `git log`: last change #213 (categories), not touching this.
**Status**: FIXED in group G10 (issue #527). `LiveActivityController.report` marks every other Mac not live: the app follows one Mac at a time, so the Mac shown before keeps the time it was last loaded, a newer sealed report for it wins, and `busy` and the end of the activity follow the relay's numbers. Test: `AlondraLiveActivityTests` `LiveActivityControllerTests.aMacNoLongerShownNeverCoversWhatTheRelayLaterSaysOfIt` (the sequence above, then `background()`). Ablation: without the line in `report` the test fails (mac-a republished with the current time and the activity not ended); restored, it passes.
- **Invalid state/transition and broken invariant**: "the app only writes over what the relay pushed for the Macs it has newer news about" (`apple/Data/LiveActivity/Sources/LiveActivityController.swift::LiveActivityController`; `docs/architecture/live-activity.md`, "The app writes the Macs it is connected to in the clear").
- **Evidence**:
  1. Only the selected Mac's scene reports: `liveActivity.controller.report(macID: services.macID, ..., live: store.connection.isConnected)` (`apple/iOS/ViewsShipping/AppScene.swift::liveActivity`, `apple/iOS/ViewsShipping/AppScene.swift::activityCounts`). On Mac switch the scene is rebuilt (`.id(ObjectIdentifier(services))`, `apple/iOS/ViewsShipping/AppScene.swift::liveActivity`) and nobody sends a last `report(..., live: false)` for the previous Mac; `keep(macIDs:)` only removes unpaired Macs (`apple/Data/LiveActivity/Sources/LiveActivityController.swift::keep`, `apple/iOS/ViewsShipping/AppScene.swift::liveActivity`).
  2. On each `apply`, every Mac with `live == true` gets `heardAt = now` (`apple/Data/LiveActivity/Sources/LiveActivityController.swift::apply`), enters `known` even if there is a sealed report (`apply`), is published with `measuredAt = now` (`apply`) and makes the relay's sealed report for that Mac count as old and be removed from the state (`outdated`, `apply`).
  3. The extension sums the newest report per Mac by `measuredAtMs` (`apple/Data/LiveActivity/Sources/ActivityContentState.swift::measuredAtMs`), so the frozen one wins.
  4. `busy` and the end of the activity are decided with those numbers (`apple/Data/LiveActivity/Sources/ActivityContentState.swift`): if the previous Mac had cards at the switch, the activity never ends; if it had zero and later fills, the app ends it on the next `apply` even though the relay says it is busy.
  5. Each relay push replaces the whole content (without `reports`) and corrects the screen, but the next `apply` (any change of the new Mac's counts, going to foreground or background, the ActivityKit notice) writes the frozen numbers again.
- **Minimal sequence**:
  1. Mac A selected with 3 cards, connected: the app reports A=3, `live=true`.
  2. The user switches to Mac B in Settings.
  3. In A the 3 cards are answered from the terminal; the relay sends A's sealed envelope with 0.
  4. Any change of B arrives or the app goes to background: `apply` publishes A=3 with the current time and removes A's envelope; the lock screen says 3 in the tray again and the activity does not close.
- **Impact**: wrong visible state (see severity); the activity cannot end or ends wrongly.
- **Deterministic test and ablation**: in `apple/Data/LiveActivity/Tests/LiveActivityControllerTests.swift` with the existing `Harness`: `report(3, mac: "mac-a", live: true)`; `report(0, mac: "mac-b", live: true)`; `harness.now += 60`; `harness.opened = [ActivityReport(macID: "mac-a", ..., counts: 0, measuredAt: harness.now)]`; `background()`. Assert the last published state gives 0 for mac-a and the activity ends (or is in grace). Today it publishes 3 for mac-a with `measuredAt` later than the envelope. Ablation: remove the fix.
- **Expected fix and files**: when a Mac stops being shown (scene change, background) report `live: false` for it, or let the controller refresh `heardAt` only for the active scene's Mac; the timestamp of an app report must be that of the last loaded view, not of the `apply`. Files: `LiveActivityController.swift`, `AppScene.swift`.

#### F-CLIENTS-A5 · If preparing an answer fails, the queue (iPhone) and the sidebar (Mac) leave the card "sending" forever
**Class**: CONFIRMED · **Severity**: S3 · **Probability**: low (prepare only fails in a final way: unreadable local store, revoked device, Mac journal that disappears) · **Overlap**: none.
**Status**: FIXED in group G10 (issue #527). The iPhone queue half was already fixed on `main` by `77d49758b` (#533): `TriageFeature` gives the card back on `.actions(.undelivered)` (test `TriageFeatureTests.testAnAnswerThatCannotBeSavedOnThePhoneBringsTheCardBackAtOnceWithItsTextAndTheError`). The Mac sidebar still kept the card «sending» and said at 30 s that the Mac had not confirmed it. `ActionFeature.send` now emits `.settled(request, applied: false)` before `.undelivered` when preparing fails, so every screen ends its optimism; the Mac keeps the card out until the daemon's next sidebar, with the reason, as for any answer that did not go through. Tests: `AlondraFeaturesTests` `ActionPreparationTests.testFailedPreparationKeepsTheWrittenReplyWithoutClaimingItMayHaveArrived` (now requires the `.settled`), `AlondraMacServiceNavigationTests` `MacAnsweringTests.anAnswerThatCannotBePreparedIsNoLongerSendingAndNeverSaysTheMacDidNotConfirmIt`. Ablation: without the `.settled` both fail (the Mac test: still `isSending`, no reason, overdue after 30 s); restored, they pass.
- **Invalid state/transition and broken invariant**: every `sending` entry of `Optimistic` ends in `settle` or an epoch change (M-CLIENTS-A3).
- **Evidence**:
  1. `ActionFeature.send` emits `.sending(request)` before preparing and, if `prepare` fails, only `.undelivered(request, ...)`, without `.settled` (`apple/Features/Sources/ViewsUI/ActionFeature.swift::send`; `.settled` only comes from `deliver`, `deliver`).
  2. `TriageFeature` starts the optimism at `.sending` (`apple/Features/Sources/Triage/TriageFeature.swift::TriageFeature`) and does not handle `.actions(.undelivered)` (it falls into `case .cards, .delegate: return .none`, `TriageFeature`); the Mac likewise (`apple/Features/Sources/Workspace/MacPresentationFeature.swift::MacPresentationFeature`, `358-361` does not call `settle`).
  3. At 30 s `answerOverdue` shows it again with "Your Mac hasn't confirmed your answer..." (false text: it never went out), and `isSending` stays true: `forgetOverdue` keeps it overdue and `keepWindowObserved` never releases its state (`apple/Features/Sources/Shared/Optimistic.swift::forgetOverdue`, `apple/Features/Sources/Triage/TriageFeature.swift::keepWindowObserved`).
  4. If the user answers it again successfully, `settle` sees `isSending` and does not remove it from the queue until the next view (`apple/Features/Sources/Triage/TriageFeature.swift::settle`).
- **Minimal sequence**:
  1. The encrypted intent store fails to write (disk full).
  2. The user answers a card: it disappears.
  3. The card shows the real error for an instant (it is hidden).
  4. At 30 s it returns with "your Mac has not confirmed", and stays marked as sending until the epoch changes.
- **Impact**: false notice and a card stuck as sending; a later successful answer is not removed from the queue until the next view.
- **Deterministic test and ablation**: a `TestStore` of `TriageFeature` with `viewsClient.prepare` throwing `ViewActionIntentError` and `TestClock`: after `.submit` on the card, assert the card returns immediately (without waiting 30 s) and `optimistic.isSending(id) == false`. Today it waits 30 s and stays `isSending`. Ablation: remove the new `.settled(request, applied: false)`.
- **Expected fix and files**: emit `.settled(request, applied: false)` also when preparation fails (or treat `.undelivered` as `settle`) in `ActionFeature.send`. File: `ActionFeature.swift`.

### Hypotheses (Apple part)

#### H-CLIENTS-A1 · Answers of a previous epoch stay on disk forever
`resumeDeliveries` and `reconcilePending` only touch those of the current epoch (`apple/Data/Feed/Sources/ViewTransport.swift::resumeDeliveries`, `apple/Data/Feed/Sources/ViewTransport.swift::reconcilePending`) and `prepare` only removes them from memory (`prepare`); nothing discards them from the store after a Mac epoch change if there is no running delivery that sees the active epoch differ (`keepDelivering`). Missing: checking in `ActionIntentDatabase` whether they count toward the capacity cap (`capacityExceeded`); if they do, after several epoch changes the iPhone would be unable to prepare answers.

#### H-CLIENTS-A2 · On removing a Mac, its pending answers stay encrypted on disk
`forgetMac` to `stop` to `Connection.deactivate` does not delete `action-intents` nor `operations` of that scope (`apple/Data/Account/Sources/Composition/AccountSession.swift::forgetMac`, `apple/Data/Pairing/Sources/ApprovedSessionRegistry.swift::ApprovedSessionRegistry`). Missing: checking whether something purges them at startup. Only disk space, S3.

### M-ENGINE-31 · Silent work and bounded connectivity recovery (implicit, memory only)

```toml state-machine
id = "M-ENGINE-31"
code = ["crates/daemon-engine/src/silent_blocks.rs::Watched", "crates/daemon-support/src/silent_work.rs::Inactivity", "crates/daemon-support/src/silent_work.rs::ConnectionWatch", "crates/engine-ports/src/api.rs::NetworkRecovery"]
truth = ["memory"]
```

- **Truth and transitions**: the daemon keeps one watch per node, one sample tracker per process birth
  identity and one warning tracker per background job id and start time. Output or two CPU seconds of
  progress reset the inactivity baseline; unknown measurements, decreasing CPU and a backwards clock
  restart it. User, capacity and dependency waits are excluded. Completing the task drops its watch.
- **Privacy block**: after a minute without progress, the sampler accepts only numeric call-graph rows of
  the main thread and exact filesystem syscall symbols. Two consecutive samples with at least 90% in one
  such call, and five minutes without progress, produce `MacOsPrivacyDialog`. A failed or healthy sample
  clears the consecutive count. Immediately before recovery, the daemon checks output, CPU, identity and
  eligibility again. This is evidence of a possible permission dialog, not proof of the user's answer.
- **Recovery through M-ENGINE-4**: `recover_blocked` reserves one retake per task, rechecks typed holds and
  removes only the owner whose host still has the sampled birth identity, under the owners' lock. It stops
  that host before telling the node the specific reason and taking over the same session. A stop failure,
  replacement identity or a user pause that arrives during stopping cannot receive an automatic reason or
  continuation. The existing user resume or lifecycle recovery owns what happens after that pause.
- **Background warning**: after thirty minutes with no output and less than two CPU seconds, the node
  receives a warning; the command keeps running. Only successful notification acknowledges it, once for
  that job. File metadata attributes a job's own descendants without counting an active sibling. When
  attribution is unavailable, the whole CLI tree is a conservative fallback only for a single background
  job; ambiguous multi-job measurements delay the warning. Temporary holds preserve acknowledgements.
- **Network**: a disconnected-to-reachable edge offers one continuation. The provider-wide `ApiWatch`
  budget is shared with the existing outage schedule: at most five continuations, and none six hours after
  the outage began. Failed notification refunds only its own outage generation. The silent node also keeps
  its own edge and attempt count. A successful root result resets recovery; tools, child results and HTTP
  probes do not. Exhausting the budget leaves existing provider holds and manual controls available.
- **Concurrency and restart**: the sampler is a single loop; reports and the provider budget are mutex
  protected, and host recovery uses the owners and retakes locks. There is no new file or stored format:
  detector baselines, warning acknowledgements and retry budgets restart fresh with the daemon. Time only
  schedules measurements and bounds automatic recovery; stopping still needs the two filesystem samples.
