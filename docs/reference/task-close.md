# How a task ends

When a task ends on its own and what happens to its worktrees. The specs under
`specs/task-close/` are the source of truth; where this page disagrees with one, the spec wins.

## A task whose work is merged
<!-- section: task-close.merged-work-overview explains: task-close.merged-work, decision:a-task-whose-work-is-merged-ends-by-itself -->

A task that is paused or waiting when the last of its pull requests is merged ends as
delivered, with or without a final result. Paused covers a pause by the user and one by
Alondra; waiting covers waiting for other tasks, for the user's answer and for a free slot.
The merge Alondra observes is the event, and the daemon's start covers tasks that were already
in that state. Its open cards are withdrawn and its worktrees released.

Four cases do not end this way. A task whose agent is in a turn only gets the merged notice,
as before. A task that declared work after the merge keeps waiting for that work. A task with a
message of the user not yet delivered to its agent stays as it is, so the message is not lost.
A task with points of its approved plan without evidence asks the user once: close it, or
resume it with the merged notice. A task with no pull request never ends this way, even if its
branch has no commits of its own.

## Commits cited as evidence after a branch update
<!-- section: task-close.rebased-evidence-overview explains: task-close.rebased-evidence -->

A final result can cite a commit of the branch as the evidence of a point of its plan. Replaying a branch on its base gives every commit a new hash, so a cited commit counts when the branch holds it or holds a commit with the same change. A commit whose change the branch does not hold, or that the repository does not know, is refused with `evidence_commit_not_in_work`.

## Releasing the worktrees of a task that ends
<!-- section: task-close.worktree-removal-overview explains: task-close.worktree-removal, decision:an-ended-task-keeps-only-the-worktrees-the-user-kept -->

Every end releases every worktree the task holds. A worktree with nothing unsaved is removed
without asking; a branch whose tip is the head of a merged pull request of the task counts as
saved even when its remote branch was deleted after a squash merge. Uncommitted files or
commits on no remote raise one card per task naming each worktree and what it holds, with
"Discard the work" and "Keep the worktrees". Only keeping leaves a worktree on disk.
Answering "Leave it open" on the card of a close that failed keeps the session running and still
releases the worktrees.

## Worktrees an agent made on its own
<!-- section: task-close.unrecorded-worktrees-overview explains: task-close.unrecorded-worktrees -->

An agent may run `git worktree add` itself, in its repository or in another. When the task
ends, Alondra lists the worktrees of each project it knows and of the repository of every
worktree the task recorded, such as a local copy outside the projects folder, once per
repository. It takes as the task's the ones whose folder is named exactly after the task and
the ones on the head branch of one of the task's pull requests, never a main checkout and
never a worktree of another live task, and releases them like the recorded ones.

## The sweep at the daemon's start
<!-- section: task-close.startup-sweep-overview explains: task-close.startup-sweep -->

Each start of the daemon releases, with the same rules, the worktrees that done and cancelled
tasks still have on disk. Worktrees an older version marked as kept after "Leave it open" are
released; worktrees the user kept on the unsaved work card stay. Folders named after no task
Alondra has and worktrees of live tasks are not touched. Nothing is swept between two starts
unless a task ends.

## What the rules may reach
<!-- section: task-close.boundary-overview explains: task-close.boundary, boundary:task-close -->

The domain rules of the component decide from the domain's state alone; only the closer and
the worktree code run git and touch the disk. The lifecycle reads from session recovery the causes of a lost
host, how many silent hosts in a row count, and the option that moves a task to another
account; that is the only component it depends on.
