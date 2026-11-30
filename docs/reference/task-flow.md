# The task flow

How a task in a project with specs gets its specs approved and validated, by one agent or in
stages, and how a task that continues another takes over its work. The specs under
`specs/task-flow/` are the source of truth; where this page disagrees with one, the spec wins.

## Specs in a task without stages
<!-- section: task-flow.specs-without-stages-overview explains: task-flow.specs-without-stages, task-flow.full-level-validator, decision:a-full-level-task-is-validated-by-another-agent -->

A task without stages is the cheaper way to work: one agent plans, builds and checks it. In a
project with specs that agent may change specs too. It is told so when it starts: a spec, a
boundary or a decision changes only when the agent proposes it with propose_specs and presents a
plan, and the user approves that plan. The card of the plan shows the specs, the user edits them
there and approving the plan approves that exact set, as with the author of a task in stages.

If the agent wrote specs before proposing them, its delivery is refused with specs_differ and the
refusal says how to go on: propose the files as they are and present a plan. It all happens in
the same task and with the same agent; no new task is needed.

Who validates the work depends on the level of the approved specs. At level light the same agent
validates it: it calls ready_for_validation, records each result with record_validation and
delivers only when everything is validated, through the same gate as a task in stages, and what
it finds unmet comes back to itself. At level full, the level for work with a new boundary or a
risk of concurrency, security or stored data, an agent never validates its own work: when it says
the work is ready, Alondra starts a new agent in the same worktree as the round's validator and
the first one ends its turn. What that validator finds unmet goes to a new agent that fixes it,
and the next round goes to a validator again. The delivery card says which happened: «Validated
by the same agent that did the work», or «Validated by a separate agent», as in a task in stages.

## Captures are not specs
<!-- section: task-flow.evidence-at-delivery-overview explains: task-flow.evidence-at-delivery, decision:approved-evidence-is-not-a-spec-change -->

A judged scenario names its captures with an @evidence pattern, and those captures usually live
next to the spec, in a captures folder of the component. They are the evidence of a judgment, not
a spec, so the gate that refuses unapproved changes under the specs folder with specs_differ lets
them through: an image that a pattern the user approved matches may be added, replaced or removed
without a new approval. A pattern counts as approved when its feature file is as the user approved
it for the task or as the base branch holds it; a pattern the agent added on its own exempts
nothing. The exemption covers only images, never a feature file, a boundary, the settings, a
decision, a reference page or an image a spec cites as a mockup or a diagram, even when the
pattern reaches it. A changed capture still asks for its judgment again, because it changes the
judgment's fingerprint.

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
implementer resolves what blocked the delivery, it runs alondra spec validate. If it lists
something, a new validator checks only that; if it lists nothing, the implementer delivers.

In a task without stages of level light the agent that validates is the one that did the work, so it is told
to fix what blocks the delivery and go on, with no new agent.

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

## What the rules may reach
<!-- section: task-flow.boundary-overview explains: task-flow.boundary, boundary:task-flow -->

The component owns the domain's rules for stages, specs, validation and continuations. They decide
on the domain's state alone and read a worktree only through the spec engine and the domain's
ports, the only component they depend on being the spec engine. Their tests are in one file per
suite: the rules suite and the views suite.
