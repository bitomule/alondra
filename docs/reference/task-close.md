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

## A merged task with a point of its plan undone
<!-- section: task-close.undone-points-overview explains: task-close.undone-points, decision:a-point-left-undone-is-the-users-decision -->

A plan can hold a point for after the merge, such as repeating a measurement two weeks later. When
the delivery is accepted and merged and the agent will not do that point in the task, it says so as
it finishes its cleanup, with the reason of each point. It has to name every point without
evidence, and none that is already proved.

The user gets one card with the text of each point and its reason. **Close without doing it** ends
the task with its accepted delivery and records the point as not done: the screen of the task says how
much of its plan was done, for example 7 of 8, and why the point was left. **Go on with the task** sends the agent
back to it with what the user wrote. The card leaves by itself if the point is proved or if
another task takes it, which the agent is told so it can finish; the agent can ask again later. Reopening the task makes the point pending again.

The card about a paused task whose work is merged records its points as not done in the same way
when the user closes the task. A plan presented after the acceptance is still not reviewed; the
answer tells the agent this way out.

## Commits cited as evidence after a branch update
<!-- section: task-close.rebased-evidence-overview explains: task-close.rebased-evidence -->

A final result can cite a commit of the branch as the evidence of a point of its plan. Replaying a branch on its base gives every commit a new hash, so a cited commit counts when the branch holds it or holds a commit with the same change. A commit whose change the branch does not hold, or that the repository does not know, is refused with `evidence_commit_not_in_work`.

## Releasing the worktrees of a task that ends
<!-- section: task-close.worktree-removal-overview explains: task-close.worktree-removal, decision:an-ended-task-keeps-only-the-worktrees-the-user-kept -->

Every end releases every worktree the task holds. A worktree with nothing unsaved is removed
without asking; a branch whose tip is the head of a merged pull request of the task counts as
saved even when its remote branch was deleted after a squash merge. Uncommitted files or
commits on no remote raise one card per task naming each worktree and what it holds, with
"Discard the work" and "Keep the worktrees". Only keeping leaves a worktree on disk for good; one
another program locked stays while the lock lasts, as "Worktrees no task recorded, and worktrees
left locked" says below. Answering "Leave it open" on the card of a close that failed keeps the
session running and still releases the worktrees.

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
released; worktrees the user kept on the unsaved work card stay. Worktrees of live tasks and of
no task are covered by the two sections below. Nothing is swept between two starts unless a task
ends or comes to wait.

## Worktrees only while the task has a node
<!-- section: task-close.idle-worktree-release-overview explains: task-close.idle-worktree-release, decision:a-waiting-task-frees-its-published-worktree -->

A task's worktree is made when the task is admitted to a node, not when it is launched into the
queue. A start that fails after its worktree was made removes it again. When an open task comes
to wait with no agent process running, and at each start of the daemon, Alondra removes the
folder if it has no uncommitted or untracked file and every commit is in the default branch or
on a remote, keeps the branch and records the worktree as "released while idle". Before the
task's agent starts again, or whenever its folder is missing, the folder is made again at the
same path on the same branch. The worktree of a task whose agent process still runs stays, and so
does one where a command the node handed to Alondra runs, until the node was told how it ended.
One another program has locked (`git worktree lock`) stays too, with its record as it was, until
the task comes to wait again or the daemon starts without that lock; and so does one where specs
the user approved are still to be written.
Each release logs the worktree, its task, the reason and the space it freed. The start also logs
one line with how many waiting tasks gave up a worktree and how much space that freed. What a
deletion could not finish is deleted by the next one, and never keeps the task from going on.

## A folder that is no longer a worktree
<!-- section: task-close.broken-worktree-overview explains: task-close.broken-worktree, decision:a-broken-worktree-is-made-whole-in-place -->

A program that was still writing can make a released folder again, and a worktree can lose its
`.git` file. Before an agent starts, Alondra checks that the task's folder is a worktree. If git
still has its record, the `.git` file is written again and the missing tracked files come back,
with every uncommitted change in place. If not, the worktree is made from the task's branch and
the files found in the folder are put back. A file that differs from the branch's goes to
`alondra-recovered/`, where git shows it as untracked and the node decides what to do with it. The
user is asked nothing. A restart halfway goes on from where it stopped.

## Worktrees no task recorded, and worktrees left locked
<!-- section: task-close.orphan-worktrees-overview explains: task-close.orphan-worktrees, decision:only-an-ended-tasks-worktree-is-removed -->

At each start of the daemon and when a task ends, a worktree that a done or cancelled task
recorded as its own is removed when it is unlocked, clean and every commit is in the default
branch or on a remote. Its branch stays. A worktree no task ever recorded, such as the folder of
a release or of a session started by hand, is never removed however clean it is; "alondra
doctor" lists it with its path. The one exception is a subagent folder nobody owns, described
under "Subagent worktrees nobody owns" below. The release script locks its worktree while it runs.

When another program has locked (`git worktree lock`) a worktree the ending task recorded, the
task ends all the same, without a card. The folder stays untouched and its record ends as "left
locked". No timer watches the lock: the next start of the daemon tries again. If the lock is
still there, nothing changes. If it is gone, a folder with nothing unsaved is removed and its
record becomes "removed", and one with unsaved work raises the usual card, even if an earlier card
about the same folder was answered before the task was reopened. The end of another task also
removes the folder when it is unlocked and clean. Answering "Discard the work" while another
program has the folder locked deletes it only once the lock is gone, at the next start at the
latest. If another open task works in the folder, the record ends as "handed over", locked or not.

## A task cancelled while it is taken over
<!-- section: task-close.cancelled-task-overview explains: task-close.cancelled-task -->

When a task's host ends or the daemon starts again, Alondra takes the task's execution over with a
new host. If the user cancels the task in the meantime, the takeover steps aside: no host starts
only to be closed, and the user is asked nothing. The end of the host a cancel stops is no
failure, so the cancelled task offers no crash report for it. A failure from before the cancel is
still offered, because its report still explains something.

## Subagent worktrees nobody owns
<!-- section: task-close.orphan-subagent-worktrees-overview explains: task-close.orphan-subagent-worktrees, decision:an-ownerless-subagent-worktree-is-alondras-to-clean -->

A subagent with an isolated worktree leaves a folder named `agent-` and an identifier under
`.claude/worktrees`. When no task holds it, Alondra cleans it: at each start of the daemon and
each time the orchestrator ends a turn it lists the worktrees of every project it knows. A
folder with nothing unsaved is deleted and its branch stays. One with uncommitted files or
commits on no remote goes to the unsaved work card, asked once, and only the user's answer
deletes it. A folder that a live task's session made or works in, one git has locked while its
subagent runs, and a folder with another name are left alone.

## What the rules may reach
<!-- section: task-close.boundary-overview explains: task-close.boundary, boundary:task-close -->

The domain rules of the component decide from the domain's state alone; only the closer and
the worktree code run git and touch the disk. The lifecycle reads from session recovery the causes of a lost
host, how many silent hosts in a row count, the outcomes of a host's end, and the option that
moves a task to another account; that is the only component it depends on.

## A task that closes while it changes session
<!-- section: task-close.session-change-overview explains: task-close.session-change -->

The close of a delivered task sends it a request that may wake it into a new session, because its conversation's prompt cache expired. While that change runs Alondra itself holds the earlier host's folder, so trying to take that host over failed with "the host lock ... is still held after 0 holder(s) ended" and the close waited 300 seconds. Now the close waits for the change to be done or aborted, then ends the host the task has, and records no failed attempt. A host folder only Alondra holds is named that way in any failure.
