# The task flow

How a task in a project with specs gets its specs approved and validated, by one agent or in
stages, and how a task that continues another takes over its work. The specs under
`specs/task-flow/` are the source of truth; where this page disagrees with one, the spec wins.

## Specs in a task without stages
<!-- section: task-flow.specs-without-stages-overview explains: task-flow.specs-without-stages, decision:one-agent-may-validate-its-own-specs -->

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

## When a validator cannot deliver validated work
<!-- section: task-flow.blocked-delivery-overview explains: task-flow.blocked-delivery, decision:a-validator-judges-only-the-code-against-its-specs -->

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
so the two never disagree. It lists what the spec engine finds not valid there, and also every
ledger entry the branch changed that no validator recorded in Alondra with that fingerprint and
verdict: an entry written with alondra spec run or alondra spec record outside a round, or at a
commit other than the one its round validated. The spec engine alone finds such an entry valid,
so alondra spec validate does not show it, but the delivery refuses it as unrecorded. Listing it
lets a validator judge it and record it, and the delivery then goes through without removing
anything from the ledger. When a delivery is refused for such an entry and no round is open,
the refusal says to ask for validation.

In a task without stages the agent that validates is the one that did the work, so it is told
to fix what blocks the delivery and go on, with no new agent. That includes work it had to change
after the commit its round validates, such as a build the base branch broke: it ends the round
with end_validation saying what changed and why, and asks for validation on its new commit, which
opens a new round there. While the round is open, asking for validation is refused, and the
refusal names that way out.

## A task that continues another
<!-- section: task-flow.continuation-overview explains: task-flow.continuation, decision:a-continuation-owns-the-open-pull-requests, decision:validations-carry-over-to-a-continuation -->

The orchestrator may create a task that continues another when the first cannot finish its work.
The new task takes the original's open worktrees, its checklist and its open pull requests in the
same step, so each pull request always has one live owner. From then on cancelling the original
raises no card and closes nothing on GitHub, the original cannot register the pull request again,
and it never gets a new agent while the task that continues it is not finished. The sweep that
looks for pull requests nobody owns counts the continuing task as the owner of the branch it
inherited. A continuation is refused while the original's delivery waits for the user.

The validations come along too. When the ledger of the continuing task's commit holds an entry
that a validator of the original recorded, or of any task before it in the chain of
continuations, with the same subject, fingerprint and verdict, that entry counts as recorded for
the continuing task. Work already validated on that commit is then delivered without validating it
again: asking for validation answers that there is nothing to validate, and presenting the result
is accepted. An entry whose verdict or fingerprint differs from what was recorded, or that only an
unrelated task recorded, is still refused. The check reads the original's records when the
delivery is checked and stores nothing new, so a continuation refused before this change delivers
once Alondra is updated.

## What a delivery keeps of its specs
<!-- section: task-flow.delivery-evidence-overview explains: task-flow.delivery-evidence -->

The card of a final delivery never reads a worktree: it draws what Alondra kept when the delivery
went out. Alondra keeps it for every delivery the validation gate admits, whoever presents it. After
a blocked round, the implementer that fixes what blocked it may deliver with nothing left to
validate; that card shows the same evidence as a validator's. If a delivery was stored without it,
Alondra reads the delivered commit again when it starts, from the task's worktree or, once that is
gone, from the project's repository, and joins it with the validations it saved. When the commit
cannot be read, the daemon's log says why and the card keeps saying the evidence is not available.

## The components a task keeps
<!-- section: task-flow.kept-components-overview explains: task-flow.kept-components, decision:a-task-keeps-the-components-its-specs-touch -->

Each time a task's specs are proposed, edited or changed, Alondra keeps with them, for each
component they touch, its boundary and the title and number of scenarios of up to 50 of its other
specs, read from the worktree with the change over it. Approving keeps them with the approved
specs. The screens of the task's specs draw the components from there, so they still draw after
the worktree is gone; a task stored before this reads with none.

## How a round reads its commits
<!-- section: task-flow.round-readings-overview explains: task-flow.round-readings -->

Each validation recorded in a round needs the fingerprint of its subject on the round's commit and
what the spec engine lists there against the branch's base. Alondra computes both itself from
git's objects, never from what the agent sends. A commit never changes, so Alondra reads each one
once and reuses that reading for every call that needs it: a round of any number of judgments
reads its commit once and its base once. Two calls that need the same commit at the same time share
one reading. A reading git could not finish is not kept, so the next call tries again. Alondra
keeps the readings of the last 8 commits it read.

## Waiting for a decision on the specs
<!-- section: task-flow.spec-decision-wait-overview explains: task-flow.spec-decision-wait, decision:a-spec-decision-is-a-wait-for-the-user -->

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

## What the rules may reach
<!-- section: task-flow.boundary-overview explains: task-flow.boundary, boundary:task-flow -->

The component owns the domain's rules for stages, specs, validation and continuations, and the
specs a task keeps. They decide on the domain's state alone and read a worktree only through the
spec engine and the domain's ports, the only component they depend on being the spec engine. Their
tests are the files each suite of the boundary lists: the rules, views and reading suites.

## When the default branch changes an approved reference page
<!-- section: task-flow.approved-reference-sections-overview explains: task-flow.approved-reference-sections, decision:an-approved-reference-page-is-compared-by-section -->

A reference page holds the prose of many specs, one section each. A task that approves its
section approves that section only: the rest of the page is whatever the default branch holds.
So when the default branch changes another section of the same page and the task rebases onto
it, the delivery is accepted with the page as the default branch has it now plus the task's
approved sections, and nobody has to approve the default branch's text again.

Alondra knows which sections the task changed because it keeps, with every approved file, what
the file held before the proposal. The sections the task added or edited must be exactly as
approved and the ones it removed must be gone; the other sections, the text before the first
section and their order must be exactly as on the base branch. Any other difference is a change
nobody approved, and the delivery is refused naming the page and the section.

When the base branch already holds a section the task changed exactly as approved, or no longer
holds one the task removed, that is no clash and the delivery is accepted. It happens once the
task's first pull request with the page merges, or when the task below a stacked task merges.
Only when the default branch changed the very section the task approved to something other than
what was approved is the approved text written over a version that is gone: the delivery is
refused naming that section, and a change of the specs lets the user approve it again with the
default branch's change in view. Approving the page again compares each section the task changes
with what the base branch holds at that moment, and the card shows that version in the sections
the base branch changed.

Only reference pages are compared this way. Feature files, boundaries, decisions and settings are
still compared whole, and a reference page the task never proposed is still reviewed with the
delivery rather than compared.
