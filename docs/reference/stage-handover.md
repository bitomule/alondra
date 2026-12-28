# The stage handover

What a new agent of a task in stages starts from, and the budget it must fit. The specs under
`specs/stage-handover/` are the source of truth; where this page disagrees with one, the spec wins.

## What a new stage starts from
<!-- section: stage-handover.overview explains: stage-handover.packet, stage-handover.budget, boundary:stage-handover, decision:a-stage-handover-references-the-plan-and-the-specs, decision:a-window-is-the-one-its-provider-reported -->

A task in stages changes agent when its author's plan is approved, when the implementer is ready
for validation, and when the validator sends the work back. The new agent never sees the
conversation of the one before it. It starts from a short packet Alondra writes for its role.

The packet holds what the role does, the worktree, branch and pull requests, and the validation
that concerns its role. An implementer the validator sent back gets every failed validation with
the validator's reasoning and findings, whole: they are why it was started.

Everything else goes by reference, to files the agent reads when it needs them. The approved plan
is written to `files/tasks/<task>/approved-plan.md` in Alondra's home; when the task implements
only some points of a plan in phases, the packet still says which ones. The task's record (the
original request, every message and answer of the user, the decisions on its cards and the
earlier work it builds on) is written to `files/tasks/<task>/task-records.md`. The approved specs
go by their paths in the worktree, where Alondra already writes them; a project that keeps its
specs out of the repository gets them under `files/tasks/<task>/specs/`. The task's folder goes
with the task when it closes.

The packet also says where every change of the approved specs stands: one asked for and waiting
for its draft, one waiting for the user, one the user approved (with the user's words and whether
its files are in the worktree yet) and one the user rejected. The task's record holds the user's
answer on the card of each change decided.

The packet must fit the model the new agent starts on. Its window is the one the account's catalog
gives or, when it gives none, the last one a session of that account reported for that model. When
nobody said it, the budget is 100,000 tokens. Tokens are estimated as one per three bytes of text.
A task that moves to another account carries its record in what the new agent starts from. When it
does not fit, or is over 512 KB (about 175,000 tokens), which one message to an agent cannot
carry safely, the whole record goes to `task-records.md` and the agent gets its path.

The packet and its budget are worked out from the domain's state and the paths their caller
gives them; writing the files is the caller's job.

## What a validator starts from
<!-- section: stage-handover.validator-overview explains: stage-handover.validator, decision:a-validator-starts-from-the-commit-and-the-specs -->

A validator judges the delivered commit against the approved specs without leaning on anyone's
account of the work. It starts from the worktree at that commit, the approved specs and Alondra's
instructions for validating and recording. It gets neither the plan, the task's record, the
conversation of any agent nor what an earlier validator said, and `task_context` is refused to it.

The checks to validate go by name, up to 100 with the judgments first, and `spec_validate`
lists the rest, one component at a time. So what it starts from does not grow with the rounds. The same holds when its
session starts again in the middle of a round: it goes on from what it recorded. When it delivers,
`present_result` names the points of the approved plan that need evidence.
