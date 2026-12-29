# The pull requests a task delivers

Which pull requests a final delivery carries, which approved specs each one has to hold, and what
happens to a round of validation whose pull request is closed. The specs under `specs/task-flow/`
are the source of truth; where this page disagrees with one, the spec wins.

## Approved specs when a task has several pull requests
<!-- section: approved-specs.approved-specs-across-prs-overview explains: approved-specs.approved-specs-across-prs, decision:an-approved-spec-change-is-compared-by-its-lines -->

Each approved spec file has to reach the base branch through one pull request of the task, not
through all of them. For each commit a delivery reads, an approved file is in one of three states:

| The file in the commit | What the delivery does |
|---|---|
| Has the approved change over its base | Accepts it |
| Is exactly as its base has it | Accepts it, unless the approval is still owed |
| Anything else | Refuses it, naming the file and the pull request |

An approval is still owed when its change applies cleanly over the base and no pull request of the
task carries it, open, merged or closed. The refusal then names the file, so the agent adds it to
one of its pull requests or asks for a change of specs. When the base branch removed or rewrote the
lines the change was made to, there is nothing left to apply and nothing is asked. A task whose
only open work is a text, after its pull request merged, owes nothing either.

## Delivering a stack, whole or from the bottom
<!-- section: delivered-prs.own-stack-overview explains: delivered-prs.own-stack, decision:a-task-delivers-every-pull-request-it-opens -->

A task may stack its pull requests, each on the branch of the one below. A final result with the
target `{"kind":"pull_request"}` takes every open pull request of the task. To deliver only the
finished bottom of the stack, the agent gives the commit of the highest one it delivers in `head`:
Alondra adds the open ones below it and any that is not part of the stack, and leaves out the ones
above. Those need no worktree, no passed suites and no validation yet. The task stays open and its
agent goes on with them once the delivered ones merge.

When the ones above are closed without merging, the ones below are delivered without the approved
specs only those carried. Each notice about a pull request that merged or closed counts the ones
of the task still open.

## Validating each pull request without switching branches
<!-- section: pr-records.round-of-a-pull-request-overview explains: pr-records.round-of-a-pull-request -->

A task without stages that has several open pull requests of its own repository keeps a worktree for
each. Its agent says which one it validates by passing it to "ready_for_validation" as
"owner/repo#number". Alondra reads the commit of the worktree that has that pull request's branch
checked out, and the round remembers the pull request: every result is read there and its ledger
entry is written from there, while the main worktree stays on its branch. Without a pull request,
the call reads the main worktree.

One round is open at a time. Once every check of it is met, asking for the round of another pull
request ends it and keeps its results. While something is left, the call is refused and names it.
The delivery compares each commit with the one handed over in the last round of its own pull
request, so it does not matter which was validated last.

A pull request that is not open in the task, is of another repository or whose branch no worktree of
the task has checked out is refused, and no round opens.

## A round whose pull request is closed
<!-- section: pr-records.round-of-a-closed-pr-overview explains: pr-records.round-of-a-closed-pr -->

A round of validation is about one commit. When the pull request at that commit is closed without
merging, or the last open one of the task's repository is, the round ends as blocked and says which
pull request was closed. It holds no later delivery. In a task in stages, a validator working on it
hands the work over to an implementer. A round on the commit of another open pull request goes on.
