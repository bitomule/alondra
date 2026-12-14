# Pull request trains

How Alondra handles pull requests that a task opens in other repositories and pull requests stacked on each other. The specs under `specs/task-flow/`, `specs/branch-update/` and `specs/delivery-card/` are the source of truth; where this page disagrees with one, the spec wins.

## Pull requests in other repositories
<!-- section: task-flow.other-repository-prs-overview explains: task-flow.other-repository-prs, decision:a-task-delivers-every-pull-request-it-opens -->

A task sometimes needs a change in another repository to finish its own work. The pull request it opens there is its own, and it delivers it with the rest of its work, in stages or not. Alondra reads that commit in the task's worktree of the other repository: if that repository has specs, its suites must have passed on that commit; if it has none, nothing more is asked. A task that has no worktree of that repository any more is told it needs one. Another task cannot take a pull request a live task owns, and the refusal names the task that delivers it.

## A stack reaches the user whole
<!-- section: task-flow.stacked-delivery-overview explains: task-flow.stacked-delivery -->

Every pull request of a stack gets its own card as soon as it is delivered, in stack order, from the one on the default branch up. The user may accept any of them in any order; one accepted above an open pull request waits in line and merges without another question when everything below it has merged. A pull request above one closed without merging is never merged, and its node is told.

## What the card of a stacked pull request says
<!-- section: delivery-card.stack-cards-overview explains: delivery-card.stack-cards -->

The card says which pull request it depends on, by number and title, and its place in the stack. Once accepted while the one below is open it says it is queued. A pull request of a repository with no checks says that GitHub checked nothing; the delivery asks nothing more because of it.

## Merging a stack without a cascade of conflicts
<!-- section: branch-update.stacked-pr-overview explains: branch-update.stacked-pr, decision:a-merged-stack-is-rebased-onto-the-default-branch -->

After a squash merge the next pull request of the stack still carries the commits of the one below. Alondra replays only its own commits onto the new tip of the default branch, pushes them with a lease, sets its base to the default branch and merges it in its turn, the way Graphite merges a stack. The node is woken only for a conflict in a file that is not derived or a ledger entry that no longer holds.
