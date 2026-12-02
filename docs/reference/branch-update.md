# Bringing a branch up to date with its base

How Alondra resolves by itself the conflicts that only touch derived records.

## Which conflicts Alondra resolves
<!-- section: branch-update.derived-files-overview explains: branch-update.derived-files, decision:derived-files-take-the-base-version -->

Some files are records derived from the rest of the repository, like the spec ledger: every entry carries the fingerprint of what it checked, so a stale entry shows up again when the ledger is read. When a task's branch and its base both changed such a file, Alondra takes the base's version of it, or deletes it when the base deleted it, and lets validation list again only what no longer holds. The derived files are the project's spec ledger and every path the base branch's `.gitattributes` marks with `alondra-derived`, for example `.checks/records/** alondra-derived`. A line added only on the task branch does not count. Alondra follows your setting to update a branch with its base: with rebase it replays the task's commits on the base and drops a commit left with no change; with merge it adds one merge commit. If any other file conflicts, the worktree has uncommitted changes or sits at another commit, or the branch moved on GitHub meanwhile, nothing is changed and the conflict goes to the node as before.

## What a node sees when it presents
<!-- section: branch-update.presented-pr-overview explains: branch-update.presented-pr -->

A node that presents a pull request whose only conflicts with its base are derived files gets its branch brought up to date instead of a conflict to resolve. The presentation is refused once with `pr_branch_updated`, naming the new head, and the node presents again at that head. If an entry taken from the base no longer holds there, the presentation is refused with `validation_required` naming it, as for any delivery. A conflict in any other file is refused with `pr_conflicts`, as before.

## What counts as changed after validation
<!-- section: task-flow.changes-from-the-base-overview explains: task-flow.changes-from-the-base -->

A validator delivers only what its round received. A file the branch got from its base does not count as a change after validation: the commit the implementer handed over had it as at the fork, and the new commit has it as on the base. A file the task changed, or set back to the base's text after validation, still counts.

## What the update may reach
<!-- section: branch-update.boundary-overview explains: branch-update.boundary -->

The update runs git only in the task's own worktree, pushes only to that task's branch, and depends on no component other than the spec engine.
