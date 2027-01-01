# The task flow

How a task in a project with specs gets its specs approved and validated, by one agent or in
stages, how a task that continues another takes over its work, how a task ends when it is
cancelled, how a node that waits for another task is told its wait ended, and what happens when
its node stops. The specs under `specs/task-flow/` are the source of truth; where this page
disagrees with one, the spec wins.

## Specs in a task without stages
<!-- section: specs-without-stages.specs-without-stages-overview explains: specs-without-stages.specs-without-stages, decision:one-agent-may-validate-its-own-specs -->

A task without stages is the cheaper way to work: one agent plans, builds and checks it. In a
project with specs that agent may change specs too. It is told so when it starts: a spec, a
boundary or a decision changes only when the agent proposes it with propose_specs and presents a
plan, and the user approves that plan. The card of the plan shows the specs, the user edits them
there and approving the plan approves that exact set, as with the author of a task in stages.

If the agent wrote specs before proposing them, its delivery is refused with specs_differ and the
refusal says how to go on: propose the files as they are and present a plan. It all happens in
the same task and with the same agent; no new task is needed.

Once the specs are approved, the same agent validates its work: it calls ready_for_validation,
records each result with record_validation and delivers only when everything is validated, through
the same gate as a task in stages. What it finds unmet comes back to itself. The delivery card
says that the agent that did the work validated it; a task in stages says a separate agent did.

A task without stages that has no approved specs is checked too, in a project with specs: when the spec engine
lists scenarios as not validated on its pull request's commit, its delivery is refused with
validation_required naming them, and the same agent calls ready_for_validation and validates them
itself, as the repository's own check of specs requires. It need not wait for that refusal: when its
change leaves judgments or tests of the repository stale (they read a file it changed), the agent calls
ready_for_validation before its first delivery, and Alondra opens its round as soon as it reads the
task's commit as one of a project with specs. Recording before any round is refused with no_validation,
which says to call ready_for_validation first. When the engine lists nothing, ready_for_validation is
refused with nothing_to_validate and the task is delivered as before, as it is when the project does
not use specs.

## When a validator cannot deliver validated work
<!-- section: validation-rounds.blocked-delivery-overview explains: validation-rounds.blocked-delivery, decision:a-validator-judges-only-the-code-against-its-specs, decision:a-delivery-answers-for-the-ledger-of-its-commit -->

A validator judges the code against its specs and nothing else: not the pull request, not the
hosting service, not the repository's other checks. Sometimes every validation of its round is
met and the work still cannot be delivered, because the pull request conflicts with its base or
the repository's own checks are not clean on the commit it received. The validator never fixes
that itself and never rebases. It ends the round with end_validation and says in its findings
what blocks the delivery. The refusals it meets on the way say so: a delivery refused because
the pull request conflicts, and one refused because the validator changed files other than the
ledger, both point to end_validation.

Alondra accepts that end because every validation of the round is met; it never reads the
findings to decide. The round ends as blocked, not failed, and does not count toward the three
failed rounds after which the user decides. A new implementer takes the work with the findings in
its packet. Everything the validator recorded keeps counting at the same fingerprints: after the
implementer resolves what blocked the delivery, it asks for validation again. If something is
listed, a new validator checks only that; if nothing is, the implementer delivers.

What asking for validation lists on a commit is exactly what the delivery of that commit needs,
so the two never disagree: what the spec engine finds not valid there, the same that
alondra spec validate shows. The question is the same for any branch, does this commit pass every
spec, so Alondra never compares the ledger with the base. A result the ledger holds valid counts
whoever recorded it: a validator of this task, another task, or alondra spec run and
probata judge outside any round. A ledger file no check explains blocks nothing.

In a task without stages the agent that validates is the one that did the work, so it is told
to fix what blocks the delivery and go on, with no new agent. That includes work it had to change
after the commit its round validates, such as a build the base branch broke: it ends the round
with end_validation saying what changed and why, and asks for validation on its new commit, which
opens a new round there. While the round is open, asking for validation is refused, and the
refusal names that way out.

When what the validators could not run is the reason (a suite the repository's own red checks keep
from running), two validators in a row ending the same round hand the work to an implementer with
their findings, once per task, and the user is not asked. If a later round ends the same way, the
user decides.

## A task that continues another
<!-- section: task-ownership.continuation-overview explains: task-ownership.continuation, decision:a-continuation-owns-the-open-pull-requests, decision:a-delivery-answers-for-the-ledger-of-its-commit -->

The orchestrator may create a task that continues another when the first cannot finish its work.
The new task takes the original's open worktrees, its checklist and its open pull requests in the
same step, so each pull request always has one live owner. From then on cancelling the original
raises no card and closes nothing on GitHub, the original cannot register the pull request again,
and it never gets a new agent while the task that continues it is not finished: neither a node the
orchestrator launches nor the next stage of a task in stages. The sweep that looks for pull
requests nobody owns counts the continuing task as the owner of the branch it inherited. A
continuation is refused while the original's delivery waits for the user.

The validations come along too, as for any task: the continuing task answers for the ledger of its
commit, and a valid result there counts whoever recorded it. Work already validated on that commit
is delivered without validating it again: asking for validation answers that there is nothing to
validate, and presenting the result is accepted.

## What a delivery keeps of its specs
<!-- section: delivery-coverage.delivery-evidence-overview explains: delivery-coverage.delivery-evidence -->

The card of a final delivery never reads a worktree: it draws what Alondra kept when the delivery
went out. Alondra keeps it for every delivery the validation gate admits, whoever presents it. After
a blocked round, the implementer that fixes what blocked it may deliver with nothing left to
validate; that card shows the same evidence as a validator's. If a delivery was stored without it,
Alondra reads the delivered commit again when it starts, from the task's worktree or, once that is
gone, from the project's repository, and joins it with the validations it saved. When the commit
cannot be read, the daemon's log says why and the card keeps saying the evidence is not available.

## The components a task keeps
<!-- section: kept-components.kept-components-overview explains: kept-components.kept-components, decision:a-task-keeps-the-components-its-specs-touch -->

Each time a task's specs are proposed, edited or changed, Alondra keeps with them, for each
component they touch, its boundary and the title and number of scenarios of up to 50 of its other
specs, read from the worktree with the change over it. Approving keeps them with the approved
specs. The screens of the task's specs draw the components from there, so they still draw after
the worktree is gone; a task stored before this reads with none.

## How a round reads its commits
<!-- section: validation-rounds.round-readings-overview explains: validation-rounds.round-readings -->

Each validation recorded in a round needs the fingerprint of its subject on the round's commit and
what the spec engine lists there. Alondra computes both itself from git's objects, never from what
the agent sends. A commit never changes, so Alondra reads each one once and reuses that reading for
every call that needs it: a round of any number of judgments reads each of its commits once. Two calls that need the same commit at the same time share
one reading. A reading git could not finish is not kept, so the next call tries again. Alondra
keeps the readings of the last 8 commits it read.

## Waiting for a decision on the specs
<!-- section: spec-decisions.spec-decision-wait-overview explains: spec-decisions.spec-decision-wait, decision:a-spec-decision-is-a-wait-for-the-user -->

A change of a task's approved specs, a decision proposed for them, and the question of how to go
on after a validation could not succeed reach the user on a card of Alondra's own. While such a
card waits for an answer, the task waits for the user, as it does for a question of its agent or
its plan. An agent that ends its turn then is not woken, the orchestrator gets no case about it,
and the agent's host may close while its session waits.

The card already is the wait, so nothing else records it. A blocking question or request of the
agent to the user is refused with spec_decision_open, and so is a problem the orchestrator raises
about the task. An agent that needs to ask something else asks without blocking. When the user
decides, the agent is told and goes on, and the task's count of cases about a stopped node starts
again from zero. A card withdrawn without an answer ends the wait like any other question
withdrawn unanswered: the turn counts as empty after all.

## A change of specs nobody is left to draft
<!-- section: spec-decisions.undrafted-spec-change-overview explains: spec-decisions.undrafted-spec-change -->

When the implementer of a task in stages asks for a change of its specs, the task hands over to an
author who drafts it, and the change holds the delivery until the user decides it. The author may
present a new plan instead of drafting it; once the user approves that plan, the task goes to a new
implementer and no author is left to draft the change. Such a change, which nobody can settle any
more, is dropped as rejected with the reason "Nobody is left to draft it: it was dropped". The
delivery is no longer held by it, and the implementer may ask again if the work still needs it.

Alondra checks this after every command, so a task an older release left in that state is freed by
the first command after the update, with nothing for the user to do. A change already drafted waits
for the user on its card as before, and in a task without stages the agent drafts its own changes,
so neither is dropped this way.

## How the agent hears of a decision on its specs
<!-- section: spec-decisions.approval-notice-overview explains: spec-decisions.approval-notice -->

Whatever the user decides on a task's specs (a plan with specs, a change the agent asked for, a
lasting decision of the author), the agent working on the task hears of it once. An approval that
adds files is told when Alondra has written them into the worktree, in one message that carries the
user's words, names the files and says to commit them exactly as they are. An agent told earlier
would look for files that are not there yet: on 30 November one implementer found its approved
scenario missing, could not get its work validated and asked for the same change again. A rejection,
or anything that writes no file, is told at once.

A change of role complicates when the message can go. If the change of role has not started, the
new agent's packet says what the user decided, and no message is sent. Once it started, its packet
may already be written, so the message goes to the new agent after its packet. While approved files
are still owed, ready_for_validation and request_spec_change are refused with specs_unwritten: the
agent ends its turn, Alondra writes the files and tells it to commit them.

## Cancelling a task
<!-- section: task-cancel.cancel-overview explains: task-cancel.cancel, decision:a-cancelled-task-closes-its-open-pull-request -->

A cancel always ends the task, whoever sends it, and it is always on purpose. When the
orchestrator cancels a task, the agent working on it is stopped and its host ends. A change of
role the task owed is dropped, and one already under way is aborted before a new agent takes the
task; if the new agent had already started, it is stopped too. No agent of any stage starts for
the task afterwards, and a restart of Alondra in the middle keeps it that way.

An open pull request the task had not delivered is closed on GitHub with the comment "Cancelled in
Alondra" and the task's title, as when the user cancels; its branch stays. It never reaches the
user as a delivery through a cancel, validated or not. The reply says the task is cancelled and
names the pull request it closes. A pull request the original of a continuation still holds when
it is cancelled, even one it registered after it was continued, goes to the task that continues it.

A cancel that cannot apply is refused with a code and changes nothing: the task is already ending
(task_not_active), its pull request waits for the user's review (open_pr_delivered), or a message
of the user is still unanswered (pending_user_message).

## A node that stops
<!-- section: node-stall.stall-overview explains: node-stall.stall, decision:a-stopped-node-is-never-closed -->

A node stops when its turn ends with no result, no question and nothing it waits on through an
Alondra tool. Alondra wakes it with what its task lacks, read from the task's state: a pull request
it registered and did not present, a validation it did not record, a plan the user sent back with
changes and it did not present again. Two nodes in the same state get the same wake, whatever they
wrote.

A disk short of room for one more build never explains a stop. The node is woken at once and the
stop is counted, as with room, and the wake adds that the disk is short: if that is what stopped the
node, it says so with wait_for_machine, and only then it waits for the disk, until the same node
resumes once there is room. If it waits for the user, it sends them a card, because they do not read
what it writes in its session. A delivery the user sent back is woken the same way. A node whose task
already delivered and owes nothing is neither woken nor told about the disk. A node an older version
left waiting for the disk by assumption is woken with what its task lacks.

The orchestrator answers the case of a stopped node only with an instruction; it cannot close it,
and a cancel is its own call with cancel_task. Past the limit of stops, Alondra stops the node and
the task waits for the user on a card with what it lacks and the node's last message. Nothing is
cancelled, closed or delivered and no validator starts until the user chooses to let it go on, to
review the pull request as it is (its card says it was not validated) or to cancel. A node that
stops while its delivery already waits for the user leaves that delivery card as it is.

## A node that waits for another task
<!-- section: task-waits.task-wait-overview explains: task-waits.task-wait, decision:a-wait-always-has-something-that-ends-it -->

A task waits for another only through what the domain records: its dependencies, which the
orchestrator sets and its node adds to with wait_for_tasks. What a node writes in a message never holds
or ends a wait.

Whatever ends the wait, the node of a task that already started is told in the same step. When
the other task is done, the node gets its final result and its merged pull request. When it is
cancelled, Alondra takes it out of what the task waits for by itself and tells the node why it was
cancelled, and whether its pull request had merged all the same; the node decides how to go on, or
asks the orchestrator for what replaces it. When another task continues the cancelled one, the
wait moves onto that task and the node is told it now waits for it. When the orchestrator changes
the dependencies of a started task, its node is told what changed and the reason the orchestrator
gave. A task waiting for several others is told once, when the last one ends, with all of them.

A task that has not started keeps a cancelled dependency until the orchestrator re-plans it, and
the orchestrator is told so, as before.

A turn that ended waiting for tasks of which none still holds an open wait is an empty turn: the
node is woken with what ended the wait, and the wakes and the case for the orchestrator follow as
for any node that stops. A state stored by an older version with such a node, or with a started
task depending on a cancelled one, is repaired the first time Alondra handles a command after
reading it.

## Interrupting the agent of a task
<!-- section: node-stall.interrupt-overview explains: node-stall.interrupt -->

The orchestrator's interrupt stops the turn the agent of a task is running. An agent that runs
through the Agent SDK, as every stage of a task in stages does, is interrupted through Alondra
itself. Naming an agent whose stage already ended is refused with agent_ended, naming the agent
the task runs now; an agent of the Agent SDK with no turn running is refused because there is
nothing to interrupt. Any other agent (one with no task, or with no session of the Agent SDK, such
as a `claude --bg` session left by an older release) is refused with session_unreachable.

## What the rules may reach
<!-- section: task-flow.boundary-overview explains: task-flow.boundary, boundary:task-flow -->

The component owns the domain's rules for stages, specs, validation, continuations, the close of
a task's pull request, the settlement of stalled nodes and the recovery from contradictions (a
turn end or a host loss the lifecycle could not apply, a state the host itself reports that disagrees with the lifecycle, or a signal that never arrives: the owner of a host that ended, a forced stop the host did not apply, a wake no turn took up and a decision that is gone, `crates/domain-model/src/checks/contradiction.rs`), the specs a task keeps, and the code
that tells, from one answer of GitHub, whether it is the pull request a task's record names
(`crates/engine-github/src/pr_identity.rs`). The rules decide on the domain's state alone and read
a worktree only through the spec engine and the domain's ports, the only component they depend on
being the spec engine. Their tests are the files each suite of the boundary lists: the rules,
views and reading suites, the stalls, contradictions, host states and lost signals suites of the rules, the suite that keeps every owed step but a handed input free of a deadline in the daemon's obligation watch, the contradiction journal suite of the
store's codec, the suites of Claude's and Codex's hosts for the state they report (and the one that
reports it when an owner attaches), the stages, disk
pauses, contradiction owner and wake-on-idle suites of the Agent SDK's owner, the orchestrator tools suite of the
whole engine, the adapter suite for the pull request identity code and for merging stacked pull requests (one accepted above an open one waits and merges after it, one above a closed one is never merged and its node is told), the rules suite for the cards of a stack and a stacked task's card coming at once, the carry-on suites (the rules'
`carry_on_tests.rs`, the Agent SDK owner's `carry_on_tests.rs` for a service restart, and the
simulated task histories of the machine model), and the scenarios suite, runs
of the whole system for what the user sees when a delivery of a stack gives one card per pull request at once, in stack order, when changes are requested on a delivery, when a node
is told that the task it waited for was cancelled, and for each
contradiction: a turn end Claude or Codex reports in a way Alondra cannot read, one the domain
refuses, three in a row that wake the node, give it a new host and open the orchestrator's case,
a stream that ends without a result, a host adopted after a restart that runs no turn, an input the
host was handed and lost, a host whose storage is uncertain, and a turn end Alondra could not apply
that makes it ask the host for its state; an owner that ends mid-turn, whose session Alondra takes
over; background work that ended with no turn taking up its notice, which wakes the node again; a
forced stop the host refuses, which ends that host and gives the node a new one; a stall case the orchestrator leaves unsettled, settled
when its turns end with no time passing and the node told to go on; the merge of a resting
node's delivery; and a validator that brings main into its branch with a clean merge and delivers
the merged commit.

## When the default branch changes an approved spec file
<!-- section: approved-specs.approved-reference-sections-overview explains: approved-specs.approved-reference-sections, decision:an-approved-spec-change-is-compared-by-its-lines -->

A task that approves a change to a spec file approves that change, not the rest of the file as
it stood that day. So when the default branch changes other lines of the same file and the task
brings the default branch into its branch, the delivery is accepted with the file as the default
branch has it now plus the task's approved change, and nobody has to approve the default
branch's text again, however many times the task brings it in. The rule is the same for feature
files, boundaries, decisions, settings and reference pages.

Alondra knows what the task changed because it keeps, with every approved file, what the file
held before the proposal. At delivery it merges three versions of the file the way git merges
text: that earlier text, the approved one and what the base branch holds now. When the merge is
clean, a delivered file that carries the change must be exactly its result; any other difference
from the base branch's file is a change nobody approved, and the delivery is refused naming the
file, the lines and the pull request. A file exactly as its base has it carries no change, and
[the pull requests a task delivers](delivered-pull-requests.md) says when it is asked for. When the base branch
already holds the approved change, or already removed a file the task removes, the merge is
clean and the delivery is accepted. It happens once the task's first pull request with the file
merges, or when the task below a stacked task merges.

Only when the merge clashes, because the default branch changed the lines the task approved to
something other than what was approved, or changed a file the task removes, is the approved text
written over a version that is gone: the delivery is refused naming the file and the lines, and
a change of the specs lets the user approve it again with the default branch's change in view.
Approving it again keeps what the base branch held at that moment as the file's earlier text. A
reference page the task never proposed is still reviewed with the delivery rather than compared.

A project can also stop keeping specs in a folder while a task still holds an approved file there.
The task then proposes to retire that file, and once the user approves, the file is removed and the
delivery is accepted without it. A file the task never approved outside the folders of specs cannot
be proposed, nor can new text for one it did.

Approved settings that stop keeping a folder of decisions cover its files too: a delivery that holds
those settings exactly as approved may delete them, without proposing each one. Without that
approval, or while the branch still keeps the folder, deleting one is refused, and so is changing
its text. A folder that moves counts as retired for the old files; the new ones still need
approval.

Every commit the delivery reads is compared this way: the one the task's worktree is at and the
commit of each of its pull requests, so a pull request whose branch brought the default branch in
with a clean merge is accepted too. Only the worktrees of the task's own repository are compared
with its approved specs: a worktree of another repository holds that repository's files, never
the task's approved ones, and once its pull request closes without merging no check reads it.
