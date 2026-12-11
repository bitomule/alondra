+++
id = "a-session-is-resumed-only-when-it-can-open"
title = "A session is resumed only when it can open, a session that does not open goes the way of its typed cause, and an open task's folder is locked"
status = "accepted"
date = "2026-12-11"
supersedes = []
superseded_by = ""
+++

## Context

Alondra decided to resume a task's session from its own records alone. When a cleanup tool outside Alondra removed the worktree of a paused task, every new host started Claude in a folder that no longer existed and ended before Claude said anything. Two other tasks stopped because Claude Code no longer had the saved conversation of their sessions: Alondra logged that the transcript was missing and resumed anyway. Codex relaunched a thread whose rollout was gone without end, and Antigravity started a new session without the task's records. In every case, after four hosts a card offered "Try again", which ran exactly the same launch and failed the same way. Counting hosts that end in silence decides on nothing: the provider says why a session did not open (Claude's SDK gives a typed startup failure reason, agy and Codex a JSON-RPC error code) and the process always leaves an exit status or a signal, and that is what the state machine must decide on.

## Decision

Before every host launch Alondra checks, as facts, that the task's folder exists and asks the task's provider whether the saved conversation of its session is there: Claude's transcript written from that folder, Codex's answer about the thread's rollout, agy's list of its sessions. It resumes only when both hold, or when the provider cannot tell because asking it failed. A missing folder is recreated from the task's branch (local, then remote), or from its base when the branch is gone. A missing folder or conversation starts a new session of the same provider, account and model in the same worktree, recorded with a typed cause. It starts from a handover: the request and the mission in the task's records file, the approved plan, the branch, the pull requests, the node's last message and the instruction to look at the uncommitted work first; then it gets the input the task was going on with, once.

A host that ends before its session opens records the cause its provider gave, or its exit status or signal when the provider gave none, and that cause alone decides what follows, with no count of hosts and no timed retry:
- The provider refused to resume the session: a new session with the handover, without a card.
- The work folder is unavailable: the launch check runs again, recreating it.
- A cause the user fixes outside Alondra (sign-in, organization, installation or configuration, or a reason this version does not know): a card that names it and offers "Try again" and "Cancel the task".
- No cause from the provider while resuming: a new session with the handover, without a card.
- No cause from the provider in a new session: a card that names the exit status or signal and offers to move the task to another signed-in account of the same provider or to cancel it, never to try again.
Hosts Alondra ends itself (a restart, a pause for memory, a stop) are no failure. The decision is never read from the text of an error. While a task is open its worktree is locked in git, so a forced `git worktree remove` or a prune refuses it; ending the task unlocks it.

## Consequences

A deleted folder or a lost conversation costs the task its conversation but not its work, and nobody is asked. Every stop the user sees names the cause that produced it, and no card offers to repeat what failed for a reason only a new session or another account could fix. A failure the provider does not explain stops a new session at its first host instead of after four, and shows the exit status so the bug can be found. Asking Codex about its thread costs one short call before each resume. The lock adds one git call when a worktree is made, recreated or released, and one per open task when the daemon starts. A removal with `--force` twice or `rm` still deletes the folder; the launch check recovers it. Stored causes, cards and journals of the previous versions read back as written, and their "Try again" now runs the check and recovers the task.

## Confirmation

`session-recovery.launch-check`, `session-recovery.lost-conversation`, `session-recovery.never-starts`, `session-recovery.old-cards`, `session-recovery.boundary` and `task-close.open-task-lock`.
