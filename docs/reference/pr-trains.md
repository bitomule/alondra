# Pull request trains

How Alondra handles pull requests stacked on each other. The specs under `specs/branch-update/` are the source of truth; where this page disagrees with one, the spec wins.

## Merging a stack without a cascade of conflicts
<!-- section: branch-update.stacked-pr-overview explains: branch-update.stacked-pr, decision:a-merged-stack-is-rebased-onto-the-default-branch -->

After a squash merge the next pull request of the stack still carries the commits of the one below. Alondra replays only its own commits onto the new tip of the default branch, pushes them with a lease, sets its base to the default branch and merges it in its turn, the way Graphite merges a stack. The task's worktree of that pull request then moves to the new head, where Alondra reads what is left to validate. A worktree with uncommitted changes, or with commits made after the pushed ones, is never moved. The node is woken only for a conflict in a file that is not derived, a ledger entry that no longer holds, or a worktree that could not be moved when the specs have to be read there.
