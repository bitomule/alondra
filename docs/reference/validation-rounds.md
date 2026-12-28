# Validation rounds that are not wasted

What keeps a round of validation from being spent on something the implementer could see alone.

## Suites pass before a validator starts
<!-- section: specs-without-stages.suites-before-validation-overview explains: specs-without-stages.suites-before-validation, decision:suites-pass-before-validation -->

A validator is a new agent that runs every suite and judges every scenario, so a round costs
more than running the suites. Before asking for validation, the implementer calls "spec_run"
without a component on the commit it hands over, which runs every suite not validated and a
command several suites share only once, and commits the entries it writes. A run that fails writes
nothing. Alondra reads the commit: if a suite has no pass at its current fingerprint (it failed, it
was not run, or a file of it changed after the run), "ready_for_validation" is refused with
"suites_not_passed", naming every such suite and the one tool, "spec_run", that runs
them. Alondra never runs a suite itself. A suite whose pass holds at its fingerprint is valid and
is not listed again: the validator judges the judgments the spec engine still lists.

## The repository's own check of its specs
<!-- section: spec-engine-ledger-merge.repository-check-overview explains: spec-engine-ledger-merge.repository-check -->

One test of "bazelisk test //..." loads the repository's specs with the branch's engine. It used
to fail while any judgment was missing, so the whole suite could never pass before a validator had
recorded them. It now fails only on what the implementer can fix: specs or a ledger that do not
load, a ledger file of nothing, a suite without a pass, a scenario no test declares or whose test
is in no suite, a judgment recorded unmet, or a document a validation reads that cites a line of a
file. Judgments not recorded yet are left to the delivery,
which refuses a commit without them.

## A scenario that fails twice
<!-- section: validation-verdicts.repeated-failure-overview explains: validation-verdicts.repeated-failure, stage-handover.repeated-failure, decision:a-scenario-failing-twice-needs-a-spec-change-or-an-answer -->

When a validator finds the same scenario unmet in two rounds, the scenario usually asks for
something a rule of the repository forbids, such as a test that may not start a program. A third
attempt in another way wastes another round, so "ready_for_validation" is refused with
"repeated_failure" until the implementer, after the second failure, asked for a change of specs
that the user decided, or asked the user a question the user answered. The packet of every
implementer whose work came back says this, and says to ask as soon as a scenario clashes with a
rule of the repository.

## The ledger follows the project's format
<!-- section: spec-engine-ledger.ledger-format-overview explains: spec-engine-ledger.ledger-format, spec-cli.declared-format, decision:project-format-sets-the-ledger-format -->

The "format" number in "alondra.toml" says which ledger the branch's own engine reads, and the spec
commands write that one: one fingerprint per entry for format 1, the last 8 for format 2. A newer
alondra installed while a branch is in progress therefore writes what that branch can read. The
engine reads both formats always. A project moves to format 2 by changing the number in a commit of
its own, once the alondra that reads it is installed.

## How many rounds came back
<!-- section: metrics-report.validation-rounds-overview explains: metrics-report.validation-rounds -->

The weekly report shows, among the tasks that ended and went through validation, how many rounds
a validator sent back per task, what share of them had a suite failing, and how many scenarios
were unmet in two rounds of the same task. Only rounds ended as failed count. Weeks saved before
these figures existed show a dash and no change.
