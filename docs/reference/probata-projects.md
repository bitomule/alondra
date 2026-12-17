# Projects whose specs Probata reads

How Alondra proposes, validates and delivers the work of a project with `engine = 'probata'`.

## Reading a commit
<!-- section: spec-reading.probata-commits-overview explains: spec-reading.probata-commits, decision:probata-results-count-once-shared -->

Probata validates a folder and keeps its results in git outside the branches. To know what a commit
still owes, Alondra asks the Probata library in the worktree the task already has, after bringing the
results GitHub holds. It makes no other copy of the project, runs no test and moves no branch. The
worktree has to be at that exact commit with nothing left to commit: otherwise Alondra reads nothing
and says which file or commit differs. When two clones disagree about the same check, the failure
wins. The reading also says which checks rest on something the branch changed, and which results
GitHub does not hold yet.

## Validating and delivering
<!-- section: task-flow.probata-delivery-overview explains: task-flow.probata-delivery -->

The gate is the one of any project with specs: tests passed before asking for validation, every
check recorded by a validator at the fingerprint Alondra reads, and nothing but that commit
delivered. Each check is named by its rule and its method, such as
`billing/refund-what-is-left [unit]`. Nothing of the ledger is committed, so the commit that was
validated is the one delivered. Whether a test really checks its rule is not listed: Probata answers
that on demand. A delivery is refused when GitHub does not hold the results yet: continuous
integration reads them there. Running `alondra spec run` again repeats the push.

## Rules a person judges
<!-- section: task-flow.person-judgment-overview explains: task-flow.person-judgment, decision:a-person-judgment-is-the-users-answer -->

A rule can ask for a person's judgment, such as how a screen looks. The agent that validates sends
you a card with the rule and its evidence and two options, it holds or it does not. What you press
is the verdict and what you write its reason. An agent cannot give that verdict, the delivery waits
for it, and if the evidence changes later you are asked again.

## Proposing specs
<!-- section: task-flow.probata-proposals-overview explains: task-flow.probata-proposals -->

Specs are proposed with the plan and approved with it. Alondra reads the proposal with Probata over
the task's commit and refuses it with every error by file and line. The plan's card shows each file
whole, as text; to change one, request changes.
