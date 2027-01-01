# Projects whose specs Probata reads

How Alondra proposes, validates and delivers the work of a project with `engine = 'probata'`.

## Reading a commit
<!-- section: spec-reading.probata-commits-overview explains: spec-reading.probata-commits, decision:probata-results-count-once-shared -->

Probata validates a folder and keeps its results in git outside the branches. To know what a commit
still owes, Alondra asks the Probata library in the worktree the task already has, after bringing the
results GitHub holds. It makes no other copy of the project, runs no test and moves no branch. The
worktree has to be at that exact commit with nothing left to commit: otherwise Alondra reads nothing
and says which file or commit differs. When two clones disagree about the same check, the failure
wins. The reading also says which results GitHub does not hold yet. It never compares the results
with the base: a valid result counts whichever branch or task recorded it.

## Validating and delivering
<!-- section: probata-delivery.probata-delivery-overview explains: probata-delivery.probata-delivery, decision:a-delivery-answers-for-the-ledger-of-its-commit -->

The gate is the one of any project with specs: tests passed before asking for validation, every
check holding a valid result at the fingerprint Alondra reads, and nothing but that commit
delivered. A round lists only what the ledger does not hold valid, so a branch is never asked to
validate what another task already recorded. Each check is named by its rule and what runs or judges it, such as
`billing/refund-what-is-left [bazel]`. With Probata 0.14 the tests are proved together: one run of
every test of the project, `complete`, green at the content of the commit, proves every rule with a
test, and one failing test holds them all back. The round lists that run, not each test waiting for
it, and no review of a group of rules. Nothing of the ledger is committed, so the commit that was
validated is the one delivered. Whether a test really checks its rule is not listed: the validator
rejects one that does not, as the next section says. A delivery is refused when GitHub does not hold
the results yet: continuous integration reads them there. Running the pending tests again (`spec_run`
for an agent, `alondra spec run` in the terminal) repeats the push.

## Rejecting a test
<!-- section: validation-verdicts.rejected-test-overview explains: validation-verdicts.rejected-test, decision:a-validator-only-rejects-a-test -->

Nobody records in Alondra that a test passed: Probata's ledger says it. A test can pass and still not
prove its rule, so whoever validates reads the tests the work adds or changes. A good one needs no
record. A bad one is rejected with its reason and the work goes back. The rejection stays in the task
and not in Probata's ledger, so it affects no other branch. From then on that the test passes is not
enough there: it is listed again, and the work is not delivered until a validator judges it good and
says why. When the work leaves nothing to judge, no validation opens and its tests are not read.

## Rules a person judges
<!-- section: validation-verdicts.person-judgment-overview explains: validation-verdicts.person-judgment, decision:alondra-writes-the-users-judgment -->

A rule can ask for a person's judgment, such as how a screen looks. The agent that validates sends
you a card with the rule and its evidence and two options, it holds or it does not. What you press
is the verdict and what you write its reason. Alondra writes it to the ledger itself; when it cannot,
it tries again when the agent next asks for validation or delivers. An agent cannot give that
verdict, the delivery waits for it, and if the evidence changes later you are asked again.

## Proposing specs
<!-- section: spec-proposals.probata-proposals-overview explains: spec-proposals.probata-proposals -->

Specs are proposed with the plan and approved with it. Alondra reads the proposal with Probata over
the task's commit and refuses it with every error by file and line. The specs opened from the plan's
card show each new file whole and each changed one by the lines that change; to change one, request
changes or edit it yourself, as below.

A lasting decision is always kept as a Probata ADR (architecture decision record). Probata has no
ADR of the whole project: each belongs to one component, the part of the project it decides about, and
lives in the `adr` folder beside that component's specs. One that replaces another names it and
leaves its file as it was.

## Proposing many files at once
<!-- section: spec-proposals.specs-from-the-worktree-overview explains: spec-proposals.specs-from-the-worktree -->

A change can touch up to 256 spec files, 2 MB of text in all. Instead of writing every text in the
call, the agent names the file of its worktree that holds each one. Alondra reads them once, when
they are proposed, and keeps that text: it is what the user approves, even if the worktree changes
later. It reads only regular files inside the task's own worktree, never through a link, and one
file it cannot read refuses the whole call.

## The user's own edit
<!-- section: task-flow.spec-edits-overview explains: task-flow.spec-edits, decision:an-edit-of-the-specs-waits-in-alondra-until-it-is-applied -->

The user edits the specs of a task under way in the terminal (`task-specs-screen.md`). Alondra keeps
one edit per task: the whole new text of each changed file and the fingerprint of the text it
started from, at most 64 files of 128 KiB. Only the user saves, applies and discards it, and it goes
when the task ends. Applying reads it again with Probata, and that reading is the one that counts.

| When it is applied | What happens |
|---|---|
| The plan waits | The proposal changes and the plan still waits for approval |
| The plan is approved | It is a change of the specs the user approved: Alondra writes it and tells the agent that the code, its tests and their marks must follow |
| Work is being validated or waits as a delivery | The same, the validation or delivery and its merge authorizations are withdrawn, and the task goes back to the agent |

It is refused, and kept, when it has errors, when a file it changes is no longer the one it started
from, while the agent drafts a change of the specs or one waits on its card, while the agent changes
the plan after "Request changes", and while a pull request of the task is being merged. While an
edit waits the plan cannot be approved, Alondra does not merge on its own, and taking a final
delivery as good asks to discard it first.
