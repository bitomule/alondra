---
name: spec-validation
description: How the validator of a task in stages, or the agent of a task without stages, checks the work against its specs — run every suite the spec engine lists, judge whether each test really checks its scenario and each judgment scenario holds, record the results of each spec or suite together in Alondra with one call of record_validation, then deliver with only the ledgers committed (the specs', and the repository's done-check) or send the work back with end_validation. Use it when Alondra starts you as the validator of a task, or before delivering a task without stages whose specs the user approved or whose commit `alondra spec validate` lists anything on.
---

# Validating a task against its specs

You check a task's work in a repository whose `alondra.toml` turns specs on. In a task in stages
another agent implemented it, and you judge it with no stake in it. In a task without stages the
work is your own: judge it as if another agent had written it, from what the tests and the code
show and never from what you meant them to do. Specs are the only source of truth: where the plan, a comment or the
code disagrees with a spec, the spec wins.

Your context names the commit you validate, the approved specs and the validations the spec engine
listed as not validated on it, by subject and kind: judgments first, at most 100 of them, and how
many more there are (`alondra spec validate` lists them all). As the validator of a task in stages
that is all you get: Alondra gives you nothing the user, the implementer or an earlier validator
said, nor the plan, and `task_context` is refused to you. Never go looking for it: judge from the
commit and the specs. Read `docs/architecture/specs.md` of the repository for the
formats.

## What you never do

- Change code, tests, specs, boundaries, decisions or reference prose. Between the commit you
  validate and the commit you deliver only the ledgers may change: the specs' ledger
  (`<specs dir>/ledger/`) and the done-check's (`.musts/ledger/`, step 4). The delivery is refused
  otherwise (`changed_after_validation`).
- Write a ledger file by hand. Only `alondra spec run` and `record_validation` write it: a valid
  entry counts for the delivery whoever wrote it, so one written by hand lets unchecked work through.
- Fix what you find while you validate. Send it back with `end_validation`: the implementer fixes
  it, or you do in a task without stages.
- Plan, open or register a pull request, ask for a change of specs, or review another task.

## 1. Run every suite it lists
<!-- implements: command-runs/run-and-wake/guide-hands-waits-to-alondra -->
<!-- implements: spec-cli/run-component/guides-run-pending-once -->

For each component with a suite listed (`<component>/<suite>`, kind `suite`):

1. `alondra spec run`, with no component, handed to Alondra with `run_command`
   (`["alondra", "spec", "run"]`), and end your turn: Alondra wakes you with its output when it
   ends. Never wait for it with sleep, until, tail or repeated checks. It runs every suite that is not validated,
   one command after another, and suites whose commands are exactly the same share one run. It
   prints one line per suite (`met` or `unmet`) and, once per failing command, its output. Never loop over components yourself, and do
   not run `alondra spec validate` again to see what is left: that line per suite is the answer.
   A suite already validated is skipped (`already validated`).
   A suite that passes gets its ledger entry; the public surface is compared by a suite too.
2. In a project Probata reads there is nothing to record here (see below). In any other, record every
   suite it printed together, in one call of `record_validation` with your `task_id`
   and `results`: one item per suite, with `subject` `<component>/<suite>`, `check` `suite`,
   `verdict` `met` when it ended well or `unmet` when it failed, and the end of what it printed in
   `output`.
3. When one could not run at all (a tool missing, its time limit, an error before the tests
   started), its item has `verdict` `incomplete` with why in `reasoning`. Incomplete is never a
   failure and never a pass.

## How to record: together, in one call
<!-- implements: node-calls/validation-batch/guide-records-together -->

`record_validation` takes `results`, a list of 1 to 100 items, each with the fields of a single
record (`subject`, `check`, `verdict`, and `reasoning`, `nearest_wrong`, `output` or `evidence`
where its check asks for them). Always send the results in `results`, also when there is one.
Judge every scenario of a spec, or run every suite, first; then record all their results in one
call. Alondra checks the whole list before it stores anything: when any item is wrong nothing is
recorded and its refusal names every wrong item by position and subject, so fix them all and send
the whole list again. What you did not record does not count, and an unmet check sends the work
back only once it is recorded: record every result, met or not, before you end your turn.

`record_validation` also writes the ledger entry of every `adequate`, `judged`, `reference` and
`composition` item, met or unmet, from your checkout, also in a project Probata reads: never run
`alondra spec record` for what you record with it. Its answer names every entry it could not write
and why: fix that and send the call again. The entry of a suite is written by `alondra spec run`.

## 2. Judge every judgment it lists

For each scenario listed as `adequate`: read the scenario and every test that declares it (the
`spec: <spec>/<scenario>` comment above it). Decide whether those tests would fail if the
behaviour the scenario states were broken.

- Name the nearest wrong behaviour those tests would still accept (`nearest_wrong`): the smallest
  change to the code that breaks the scenario and still passes. If it is close to the scenario
  itself, the tests are too weak: `unmet`.
- A test whose assertions were loosened, that checks nothing the scenario says, or that only
  checks a negative an empty implementation satisfies, is `unmet`.
- Its item in `results` (`subject` `<spec>/<scenario>`, `check` `adequate`) carries `reasoning` (what you read and why it holds or not) and `nearest_wrong`;
  `record_validation` writes its ledger entry.

For each scenario listed as `judged`: look at its evidence (the committed captures its
`@evidence` names, or run what it describes) and judge whether it shows what the scenario says.
Its item has `check` `judged`, `reasoning` and the paths you looked at in `evidence` (the delivery shows
the user the PNG and JPEG captures the delivered commit holds at those paths, so a capture that
is not committed reads as not available); `record_validation` writes its ledger entry.

For each section listed as `reference`: read it and what it explains; its item says whether it is
still true (`check` `reference`).

Once you judged every scenario of a spec, record all its items in one call of `record_validation`
with `results`. Every judgment is labelled a
judgment wherever the user sees it: say what you checked, plainly.

## 3. Look at the scope

Your context lists files the branch changed outside the components of its specs. For each, say in
your delivery whether it belongs to the work. Behaviour the work adds that no scenario describes is
a finding: the specs must say it, so send the work back.

## In a project Probata reads

When `alondra.toml` sets `engine = 'probata'`, the steps are the same and these things change:

- **Names.** A check is a rule and its method, `billing/refund-what-is-left [unit]`; the composition
  of a parent rule is the rule alone, `billing/refunds`. Record a judgment of yours with `judged`
  and a composition (whether the rules under the parent add up to it) with `composition`. Adequacy
  is not listed: never record it.
- **Tests.** `alondra spec run` runs every test without a pass and shares the results. Never record
  that a test passed: Probata's ledger says it, and `record_validation` refuses it
  (`pass_from_the_ledger`).
- **Read the tests of the work.** Look at the diff of the branch from its base and read each test it
  adds or changes beside the rule its `spec:` comment names, as step 2 says for `adequate`: would it
  fail if the behaviour the rule states were broken? One that proves its rule needs no record. Record
  one that does not with `check` `check`, `verdict` `unmet` and, in `reasoning`, what it checks and
  what of the rule it misses; then send the work back with `end_validation`.
- **A test the round lists** (kind `check`) passes, but a validator of the task rejected it before.
  Read it again and record it as `met` or `unmet` with your `reasoning`: it is the only test recorded
  as `met`, and the work is not delivered until it is.
- **Judgments.** `record_validation` writes your judgments and compositions to the ledger. A
  `judged` item carries `reasoning`; a `composition` carries `reasoning` and `nearest_wrong`, met or
  unmet. Probata takes a judgment's evidence from the rule's `Evidence:` patterns.
- **What a person judges** (kind `person`) is never yours. Call `ask` with `judges` and the check,
  `why` and `blocking`, and nothing else of a card: Alondra shows the user the rule and its
  evidence, and their answer is the record. Then run the `alondra spec record … --by person`
  command Alondra gives you with the answer.
- **The ledger is in git outside every branch**, so there is nothing of it to commit: deliver the
  commit you validated. The delivery asks that the results reached `origin` (`ledger_not_shared`:
  run `alondra spec run`, which shares them again; ask the user when GitHub gives no permission).
- **Keep your worktree at that commit with nothing left to commit**: Alondra reads it there when you
  record and when you deliver (`uncommitted_work`, `commit_not_checked_out`).

## Validating your own work

In a task without stages you did the work and you validate it: against the specs the user approved,
and, approved specs or not, whatever `alondra spec validate` lists on your commit (a judgment or a
test that reads a file you changed) before your first delivery. Call
`ready_for_validation` once your work is committed and pushed; the round opens at once on that
commit with you as its validator, and it lists what to validate. Then follow the steps below as a
validator would. What you find unmet comes back to you with `end_validation`: fix it, commit and
call `ready_for_validation` again. If you have to change your work after the commit your round
validates, for a reason outside your specs (a build the base branch broke, a conflict with it),
end the round with `end_validation` saying what changed and why, commit the change, and call
`ready_for_validation` on the new commit: a new round opens there with what that commit still
needs. Never write ledger entries outside a round to get past it: a valid entry counts whoever wrote
it, so one written by hand delivers work nobody checked.
Your delivery passes the same gate, and its card says that the agent that did the work validated it. Be as strict as a separate validator: the user reads that
mark and weighs your verdicts by it.

## 4. Deliver, or send it back

- **Everything met** and `alondra spec validate` is clean: commit the specs' ledger, then close
  the repository's done-check (below), push, and deliver with `present_result` (`is_final` true,
  the PR in `targets`). Mark every point of the approved plan with its evidence, citing the
  scenarios it makes true as `scenario` evidence (`billing.partial/part`). In a task in stages you
  did not get the plan: `present_result` names the points that need evidence when you call it
  without them. Alondra checks the delivered commit before the user sees it: the
  engine reads it clean, the specs are the approved ones, every check holds a valid result in the
  ledger of that commit, and only the ledgers changed since the commit you validated.
- **Something unmet**: record it first, as an `unmet` item with your reasoning in the same `results` as the other checks; then
  `end_validation` with `findings` (what failed, why, and where), and end your turn. The work goes back to the implementer; after the third round in a row the user decides.
- **Something could not run**: `end_validation` with why; a new validator tries once more, then an
  implementer takes the work with your why, so say exactly what has to change for it to run.
- **Everything met, but something outside the specs blocks the delivery**: the pull request
  conflicts with its base, or the repository's own checks are not clean on the commit you received.
  You judge the code against its specs and nothing else: never rebase, resolve conflicts or commit
  anything but the ledger to get past it. `end_validation` with `findings` saying what blocks the
  delivery, and end your turn. The round ends as blocked, not failed, and does not count toward the
  three rounds; what you recorded stays recorded, and an implementer resolves it. A delivery
  refused with `pr_conflicts`, or with `changed_after_validation` for changes you cannot take out,
  is this case.

### Close the repository's done-check after committing the ledger

Committing the specs' ledger changes the inputs of any check of the repository's done-check that
reads it (a test that loads the specs and their ledger is one), so the check the implementer left
green is pending again on your commit, and the repository's CI stays red. The implementer cannot
close it earlier: it fails until your judgments are recorded. So, in a repository that keeps a
done-check, you finish it:

1. Find it in the repository's own instructions (`AGENTS.md`, `docs/`): the command that must be
   empty or green before a commit is pushed. In a repository with `MUSTS.yml` it is
   `musts validate`, and the check to run is the one it lists as pending (`musts run <check>`, for
   example `musts run bazel-test-root`). Follow the repository's rules for running it (hand it to
   Alondra with `run_command` and end your turn, one pass at a time, never a filtered run, environment it names for private values: where the
   repository says a Mac without its private list sets `ALONDRA_PRIVATE_LITERALS=none`, set it).
2. Run it on the commit that holds the specs' ledger. A check that fails is a finding, not
   something you fix: `end_validation` with its output.
3. Commit what it wrote, and only that: the repository's check ledger (`.musts/ledger/`, plus a
   lock file only if the repository's instructions say it belongs with it). Do not commit anything
   else it produced.
4. Run the done-check's validate command again on the commit you will push; it must be empty. Then
   push and deliver. The delivery gate allows exactly the two ledgers; any other file is refused
   with `changed_after_validation`.

A repository with no done-check has nothing to close: commit the specs' ledger and deliver.

If the user answers your delivery with changes, end your turn: an implementer does that work. If the pull request receives a commit after your delivery, Alondra
tells you: bring it into your worktree and validate again only what `alondra spec validate` lists.
If that commit changed anything but the ledger, do not deliver it: `end_validation` naming those
files, and the implementer takes them. Never commit code, tests or specs yourself, before or after
a delivery: Alondra compares what you deliver with the commit the implementer handed over.
