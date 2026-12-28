# Session recovery

## Resuming a session only when it can open
<!-- section: session-recovery.launch-check-overview explains: session-recovery.launch-check, decision:a-session-is-resumed-only-when-it-can-open -->

A task's node runs in its own git worktree and, after its first turn, in a Claude session that later hosts resume. Before any host launches, Alondra looks at two facts: whether the worktree folder exists, and whether Claude Code's transcript of the session was written from that folder, which is where Claude looks for it. When both are there the session is resumed. When the folder is gone Alondra recreates it from the task's branch, from the remote branch when only that is left, or from the task's base when the branch is gone everywhere, and the task goes on in a new session. When the transcript is gone the task goes on in a new session too. A new session starts with a handover: the approved plan, the branch, the open pull requests and the file of the task's records, which holds the mission. It runs the task's model and effort as the account's catalog of models offers them now, not as it did when they were chosen. The task's line says why it has a new session. This runs on every launch, including the takeover after a restart and "Try again" on an old card, and asks the user nothing. If the daemon stops after recreating the folder and before asking for the new session, the next launch finds the folder and the transcript and resumes the earlier session there, which opens.

## A session Claude never starts in
<!-- section: session-recovery.never-starts-overview explains: session-recovery.never-starts, decision:a-host-never-ends-silent -->

Sometimes Claude ends every host before saying anything even though the folder and the transcript are there. After three such failures in a row on the resumed session, Alondra records that the session never started and goes on in a new session with the same handover. If three hosts of that new session fail the same way, or the new session is cancelled before any host starts, the task goes to the state "No arranca · Alondra lo revisa": it lends its slot, so it does not count as working and another task may work meanwhile, it is not in the queue, and the orchestrator owns a case with the errors of each host. It tries again once when Alondra is updated, when the task's account changes, when the account offers the task's model again, when the user writes to it or when the orchestrator asks, and that attempt goes on in the task's own slot without queueing. An account that no longer offers the task's model or effort sends it to that state at the first refused new session, and the task keeps its model. The user gets no card. A signed-out account keeps its own card with "Try again", and a full disk waits for room.

## How a host ends
<!-- section: session-recovery.host-outcome-overview explains: session-recovery.host-outcome, decision:a-host-never-ends-silent -->

Every end of a host has a typed outcome: it gave its result, it ended without a result (even with exit code 0), the session it should resume is missing, it could not be spawned, Alondra stopped it because it wrote nothing for its input, or Alondra restarted. The outcome is recorded in the same step that records the host dead, and the input it was handed stays owed. The task keeps the slot it owns, and its next host takes that input. A missing session goes on in a new session at once and is never resumed again. Failures in a row are counted, a start that never ran included; a restart of Alondra does not count, and a result resets the count. A host is alive, dead or unknown: after a restart, a host whose process still exists but has not reported is unknown, and no other host starts for its task and its folder stays until its owner attaches and it reports, while a host whose process is gone is dead at once. Stop cards written by 0.3.102 for a lost host are withdrawn after the update and their tasks go on.

## A host launch Alondra refuses
<!-- section: session-recovery.refused-launch-overview explains: session-recovery.refused-launch, decision:a-refused-launch-goes-on-in-a-new-session -->

Before starting a host process Alondra checks what it hands the host: its startup data must not be empty and must not exceed 256 KiB. A launch refused by one of those checks would fail the same way every time, so Alondra records it as a refused launch with its cause, not as a host it could not reach, and the task goes on by itself in a new session that starts from the task's files, as after a reset. Only if the new session's launch is refused too does the user get a card, the only one about a host that does not start. It says what failed and offers to move the task to another signed-in account of the same provider or to cancel it; Alondra never picks another account by itself and never offers "Try again" for this. A host that started and does not answer is not a refused launch: it counts as one more failure in a row, another host takes its place once it is proved dead, and the user gets no card.

## A lost folder
<!-- section: session-recovery.lost-folder-overview explains: session-recovery.lost-folder, decision:a-host-never-ends-silent -->

A task's folder is recreated where it was from its branch, whether the task made it or inherited it from the task it continues. When git cannot recreate it there, the task gets a new folder on the worktrees volume from its branch, or from the default branch when its pull request is merged and the branch is gone, records it and goes on in a new session. A folder that comes back at the same path before the next launch is used as it is. A message to a task whose folder is lost is accepted and reaches its next host. Cancelling is never the only way out.

## Cards left by the previous version
<!-- section: session-recovery.old-cards-overview explains: session-recovery.old-cards -->

Tasks already stopped on an "Alondra could not resume its session" card keep that card after the update. Answering "Try again" on it now runs the same check, so a task whose folder was deleted gets it back from its branch and goes on in a new session.

## What session recovery may reach
<!-- section: session-recovery.boundary-overview explains: session-recovery.boundary -->

The decision and its causes are domain records; the caller reads the disk and runs git through the ports it already has.

## Locking an open task's folder
<!-- section: task-close.open-task-lock-overview explains: task-close.open-task-lock -->

While a task is open its worktree is locked in git with the reason "Alondra task <id> is open". A cleanup that runs `git worktree remove --force` or `git worktree prune` then leaves it alone. Worktrees of tasks open when the update arrives are locked when the daemon starts. Ending the task unlocks the worktree before removing it, and a worktree the user keeps after the end is unlocked because it is theirs. Deleting the folder with `rm` is still possible; the launch check recovers from it.
