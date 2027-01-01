---
name: spec-validation
description: How the validator of a task in stages, or the agent of a task without stages, checks the work against its specs — run the tests, read whether each one proves its rule or state machine event, judge what the spec engine lists, record the results together in Alondra with record_validation, then deliver or send the work back with end_validation. Use it when Alondra starts you as the validator of a task, or before delivering a task without stages whose specs the user approved or whose commit `spec_validate` lists anything on.
---

# Validating a task against its specs
<!-- implements: validation-verdicts/rejected-test/the-guide-says-what-is-recorded -->
<!-- implements: probata-delivery/probata-delivery/the-skill-says-it -->

You check a task's work in a repository whose `alondra.toml` turns specs on. In a task in stages
another agent implemented it, and you judge it with no stake in it. In a task without stages the
work is your own: judge it as if another agent had written it, from what the tests and the code
show and never from what you meant them to do. Specs are the only source of truth: where the
plan, a comment or the code disagrees with a spec, the spec wins.

`alondra.toml` says which engine reads the specs. With `engine = 'probata'` in `[specs]`, follow
this guide as written; without that key, read the last section first: it replaces sections 1 to 3.

Your context names the commit you validate, the approved specs and the checks listed as not
validated on it, at most 100 of them, and how many more there are (`spec_validate`
lists them, one component at a time with `component`). As the validator of a task in stages that is all you get: Alondra gives you nothing
the user, the implementer or an earlier validator said, nor the plan, and `task_context` is
refused to you. Never go looking for it: judge from the commit and the specs.

The specs are under the specs folder: rules in `.feature` files (a `Scenario` is a rule, a `Rule`
a parent of its scenarios), state machines in the `.toml` beside them, decisions in `adr/`,
settings in `probata.toml`. A rule's id is its title as a slug after its parents':
`billing/refunds/more-than-what-is-left-is-refused`. A machine event is
`billing/Order/refund-part`. A test declares what it proves with a `spec:` comment, and
`implements:` comments mark the code.

## What you never do

- Change code, tests, specs, decisions or `probata.toml`.
- Write a ledger entry by hand. Only `spec_run`, `record_validation` and, for the user's
  answer, Alondra itself write it: a valid entry counts for the delivery whoever wrote it, so one
  written by hand lets unchecked work through.
- Fix what you find while you validate. Send it back with `end_validation`: the implementer fixes
  it, or you do in a task without stages.
- Plan, open or register a pull request, ask for a change of specs, or review another task.

## 1. Run the tests
<!-- implements: command-runs/run-and-wake/guide-hands-waits-to-alondra -->
<!-- implements: spec-cli/run-component/guides-run-pending-once -->

Call `spec_run`, once and with no component, and end your turn: Alondra wakes you with its output
when it ends. Never wait for it with sleep, until, tail or repeated checks. It runs every test of
the project together, `complete`, unless the ledger already holds a green run at this content,
shares the result and prints a `✓` or `✗` line for each check; nothing to run prints nothing. One
failing test keeps every rule with a test unproved, cited by a rule or not. Never loop over
components yourself: a run of one component records nothing.

Never record that a test passed: the ledger says it, and `record_validation` refuses it
(`pass_from_the_ledger`). A test that fails is a finding. Adequacy (whether a passing test really
checks its rule) is not listed either: never record it as `adequate`.

## 2. Read the tests of the work

Look at the diff of the branch from its base and read each test it adds or changes beside the
rule or event its `spec:` comment names. Would it fail if the behaviour were broken?

- Name to yourself the nearest wrong behaviour it would still accept: the smallest change to the
  code that breaks the rule and still passes. If that is close to the rule itself, the test is
  too weak. So is one with loosened assertions, one that checks nothing the rule says, or one
  that only checks a negative an empty implementation satisfies.
- **A state machine event** is proven only if its tests walk every source state of its
  transitions to the destination the machine gives, with each guard holding where there is one.
  Read the implementation for a transition the machine does not declare, and check that each
  refusal or guard a rule promises is tested by that rule.

A test that proves its rule needs no record. Record one that does not with `check` `check`,
`verdict` `unmet` and, in `reasoning`, what it checks and what of the rule it misses, then send
the work back. `subject` is the rule or event and, in brackets, what runs or judges it: `billing/Order/refund-part [bazel]`.

## 3. Judge what is listed

| `check` | Subject | What you do |
|---|---|---|
| `check` | `billing/refunds/… [bazel]` | A test that passes but a validator of the task rejected before. Read it again and record `met` or `unmet` with `reasoning`: the only test recorded as `met`, and the work is not delivered until it is. |
| `judged` | `billing/refunds/… [agent]` | Read the rule, its `Criteria:` and what it is judged on: the `Evidence:` files of a capture or video rule, the code marked `implements:` it otherwise. `met` only when every criterion holds. Record `reasoning` and the paths you looked at in `evidence`. |
| `person` | `billing/receipt/… [person]` | Never yours. Call `ask` with `judges` and the check, `why` and `blocking`, and nothing else of a card: Alondra shows the user the rule and its evidence, and their answer is the record. Alondra writes it to the ledger itself: you do nothing for it. |

A parent rule is proved by its own checks and its children: nobody reviews a group of rules, so
there is no `composition` to record. A capture that is not committed reads as not available on the delivery card. A test or event
without a mark (`untested`) or without a runner (`unrun`) never reaches you: the round is refused
until the implementer adds them. A `manual` rule is a reminder that blocks nothing: name it in
your delivery. Every judgment is labelled a judgment wherever the user sees it: say what you
checked, plainly.

## How to record: together, in one call
<!-- implements: node-calls/validation-batch/guide-records-together -->

`record_validation` takes `results`, a list of 1 to 100 items, each with the fields of a single
record (`subject`, `check`, `verdict`, and `reasoning`, `nearest_wrong`, `output` or `evidence`
where its check asks for them). Always send the results in `results`, also when there is one.
Judge every rule of a component (every scenario of a spec, or every suite) first; then record all
their results in one call. Alondra checks
the whole list before it stores anything: when any item is wrong nothing is recorded and its
refusal names every wrong item by position and subject, so fix them all and send the whole list
again. What you did not record does not count, and an unmet check sends the work back only once
it is recorded: record every result, met or not, before you end your turn. `verdict` is `met`,
`unmet`, or `incomplete` with why in `reasoning` when it could not be judged (a tool missing, a
file you cannot open): incomplete is never a failure and never a pass.

`record_validation` writes the ledger entry of each judgment into your checkout,
in a Probata project too: you write none yourself. Its answer names every entry it could not write
and why: fix that and send the call again.

## 4. Look at the scope

Your context lists files the branch changed outside the components of its specs. For each, say in
your delivery whether it belongs to the work. Behaviour the work adds that no rule states is a
finding: the specs must say it, so send the work back.

## Validating your own work

In a task without stages you did the work and you validate it: against the specs the user
approved, and, approved specs or not, whatever `spec_validate` lists on your commit (a
judgment or a test that reads a file you changed) before your first delivery. Call
`ready_for_validation` once your work is committed and pushed; the round opens at once on that
commit with you as its validator, and it lists what to validate. Then follow this guide as a
validator would. What you find unmet comes back to you with `end_validation`: fix it, commit and
call `ready_for_validation` again. If you have to change your work after the commit your round
validates, for a reason outside your specs (a build the base branch broke, a conflict with it),
end the round with `end_validation` saying what changed and why, commit the change, and call
`ready_for_validation` on the new commit: a new round opens there with what that commit still
needs.

With several open pull requests of the task's repository, validate each in a round of its own and
never switch the branch of the main worktree. Make a worktree for each other pull request
(`git worktree add <path> <its branch>`), register it with `register_pr` (that path in `worktree`,
its branch in `branch`) and call `ready_for_validation` with `pull_request` as
`owner/repo#number`. Its answer names the worktree of the round: read the code and judge there, and
run its tests there with `spec_run` and that path in `worktree`.
`record_validation` writes each judgment from that worktree by itself. Once every check of the
round is met, call `ready_for_validation` with the next pull request: the round ends and keeps its
results. While something is left in it the call is refused with `validation_open`, which names
it. Then deliver them together with one `present_result`.

Your delivery passes the same gate, and its card says that the agent that did the work
validated it. Be as strict as a separate validator: the user reads that mark and weighs your
verdicts by it.

## 5. Deliver, or send it back

- **Everything met**: deliver the commit you validated with `present_result` (`is_final` true, the
  PR in `targets`). The ledger is in git outside every branch, so there is nothing of it to
  commit. Mark every point of the approved plan with its evidence, citing as `scenario` evidence
  the rules it makes true by the name `spec_run` prints, without the brackets
  (`billing/refunds/a-part-of-the-order-comes-back`), listed by the round or not, and as `test`
  evidence the rest. In a task in stages you did not get the plan: `present_result` names the
  points that need evidence when you call it without them. Alondra checks the delivered commit
  before the user sees it: the engine reads it clean, the specs are the approved ones, every
  changed file has a spec and every check holds a valid result that reached `origin`
  (`ledger_not_shared`: call `spec_run`, which shares them again; ask the user when GitHub
  gives no permission).
- **Keep your worktree at that commit with nothing left to commit**: Alondra reads it there when
  you record and when you deliver (`uncommitted_work`, `commit_not_checked_out`).
- **Something unmet**: record it first, in the same `results` as the other checks; then
  `end_validation` with `findings` (what failed, why, and where), and end your turn. The work goes
  back to the implementer; after the third round in a row the user decides.
- **Something could not run**: `end_validation` with why; a new validator tries once more, then an
  implementer takes the work with your why, so say exactly what has to change for it to run.
- **Everything met, but something outside the specs blocks the delivery** (the pull request
  conflicts with its base, the repository's own checks are not clean on the commit you received):
  never rebase, resolve conflicts or commit anything to get past it. `end_validation` with
  `findings` saying what blocks, and end your turn. The round ends as blocked, not failed, and
  does not count toward the three rounds; what you recorded stays recorded, and an implementer
  resolves it. A delivery refused with `pr_conflicts`, or with `changed_after_validation` for
  changes you cannot take out, is this case.

If the user answers your delivery with changes, end your turn: an implementer does that work. If
the pull request receives a commit after your delivery, Alondra tells you: bring it into your
worktree and validate again only what `spec_validate` lists. If that commit changed code,
tests or specs, do not deliver it: `end_validation` naming those files, and the implementer takes
them. Never commit code, tests or specs yourself, before or after a delivery.

### When the merged work lacks something
<!-- implements: merged-delivery/merged-delivery -->

After your delivery is merged you may still find something missing, such as a test, while you prove
the points of the plan left for after the merge. The way back is the same, although your round was
delivered: record each check that does not hold as `unmet` with `record_validation`, at the commit
your worktree is on, then call `end_validation` with `findings` (what is missing and where) and end
your turn. A new implementer of the same task gets the findings and opens another pull request,
which is validated and delivered like the first. Never write the missing test yourself, never ask
for another task, and never send the user a card to pass it on: the user is not a messenger between
agents. With nothing missing, present what you proved as a text result: the merged commits are not
validated again, and `ready_for_validation` on one is refused with `nothing_to_validate`.

## Projects on Alondra's own engine

Without `engine = 'probata'`, sections 1 to 3 read so. `docs/architecture/specs.md` of the
repository, when it has one, has the formats.

- **Suites.** The same single `spec_run`, which prints `met` or `unmet` per suite and
  skips the validated ones. Record every suite it printed in one call: `subject`
  `<component>/<suite>`, `check` `suite`, `verdict` `met` or `unmet` (`incomplete` when it could
  not run), the end of what it printed in `output`.
- **Judgments.** `adequate`: every test with the `spec: <spec>/<scenario>` comment, judged as in
  section 2, with `reasoning` and `nearest_wrong`. `judged`: the evidence its `@evidence` names,
  or what it describes. `reference`: whether the section is still true. There are no state
  machines, compositions or person checks.
- **The ledger is committed.** Between the commit you validate and the commit you deliver only
  ledgers may change: the specs' (`<specs dir>/ledger/`) and the done-check's (`.musts/ledger/`).
  Once everything is met and `spec_validate` lists nothing, commit the specs' ledger. In a
  repository with a done-check (named in its `AGENTS.md` or `docs/`; with `MUSTS.yml`,
  `musts validate`), that commit leaves the checks that read the ledger pending: run them with
  `run_command` following the repository's rules, commit only the check ledger they write, and
  validate again until empty. A check that fails is a finding. Then push and deliver.
