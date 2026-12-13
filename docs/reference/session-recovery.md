# Session recovery

## Resuming a session only when it can open
<!-- section: session-recovery.launch-check-overview explains: session-recovery.launch-check, decision:a-session-is-resumed-only-when-it-can-open -->

A task's node runs in its own git worktree and, after its first turn, in a Claude session that later hosts resume. Before any host launches, Alondra looks at two facts: whether the worktree folder exists, and whether Claude Code's transcript of the session was written from that folder, which is where Claude looks for it. When both are there the session is resumed. When the folder is gone Alondra recreates it from the task's branch, from the remote branch when only that is left, or from the task's base when the branch is gone everywhere, and the task goes on in a new session; when that launch moves the task to another account it goes on in the same session instead, because the accounts share Claude's history and its transcript is still there. When the transcript is gone the task goes on in a new session too. A new session starts with a handover: the approved plan, the branch, the open pull requests and the file of the task's records, which holds the mission. The task's line says why it has a new session. This runs on every launch, including the takeover after a restart and "Try again" on an old card, and asks the user nothing. If the daemon stops after recreating the folder and before asking for the new session, the next launch finds the folder and the transcript and resumes the earlier session there, which opens.

## A session Claude never starts in
<!-- section: session-recovery.never-starts-overview explains: session-recovery.never-starts -->

Sometimes Claude ends every host before saying anything even though the folder and the transcript are there. After four such hosts in a row on the resumed session, Alondra records that the session never started and goes on in a new session with the same handover. Only if four hosts of that new session end the same way does the user get a card. It says that Claude does not start even in a new session, on which account, and offers to move the task to another signed-in account of the same provider or to cancel it. It never offers to try again, because that would repeat the failure. A card with the real cause in its detail and the same two ways out appears the first time a new session asked for because the earlier one cannot open is cancelled before any host starts, for example because the handover could not be prepared or the account could not start; Alondra does not ask again on its own, and a later launch asks again for a new session with the same cause, even when the folder has been recreated by then or Claude never started in the session, and never resumes the one that cannot open. A folder git cannot recreate gets its own card with git's error. A full disk waits for room instead.

## Hosts that end without progress
<!-- section: session-recovery.endless-relaunch-overview explains: session-recovery.endless-relaunch, decision:relaunches-end-without-progress -->

A task gets a bounded number of hosts that end without progress. Only a finished turn, a host Alondra stopped on purpose, or the user's answer to the task's card give them back; a takeover Alondra starts by itself, such as a daemon restart, never does. The limit of four silent hosts also applies to a session that never opened. When the hosts run out, the task goes on in a new session with its mission, approved plan, branch and pull requests; if that session runs out too, the task stops on one card that offers to move it to another account or cancel it, and nothing automatic takes it over again. A task held on that card holds no node slot. A task Alondra is starting holds a slot and reads as running, never as not started, because its state and its slot come from the same reading of its lifecycle.

## Cards left by the previous version
<!-- section: session-recovery.old-cards-overview explains: session-recovery.old-cards -->

Tasks already stopped on an "Alondra could not resume its session" card keep that card after the update. Answering "Try again" on it now runs the same check, so a task whose folder was deleted gets it back from its branch and goes on in a new session.

## What session recovery may reach
<!-- section: session-recovery.boundary-overview explains: session-recovery.boundary -->

The decision and its causes are domain records; the caller reads the disk and runs git through the ports it already has.

## Locking an open task's folder
<!-- section: task-close.open-task-lock-overview explains: task-close.open-task-lock -->

While a task is open its worktree is locked in git with the reason "Alondra task <id> is open". A cleanup that runs `git worktree remove --force` or `git worktree prune` then leaves it alone. Worktrees of tasks open when the update arrives are locked when the daemon starts. Ending the task unlocks the worktree before removing it, and a worktree the user keeps after the end is unlocked because it is theirs. Deleting the folder with `rm` is still possible; the launch check recovers from it.
