# Session recovery

How a task goes on when the session it had cannot open. The specs under `specs/session-recovery/`
are the source of truth; where this page disagrees with one, the spec wins. Locking an open task's
folder, which the same decision covers, is explained with the closing of tasks.

## Resuming a session only when it can open
<!-- section: session-recovery.launch-check-overview explains: session-recovery.launch-check, decision:a-session-is-resumed-only-when-it-can-open -->

A task's node runs in its own git worktree and, after its first turn, in a session that later hosts resume. Before any host launches, Alondra looks at two facts: whether the worktree folder exists, and whether the provider still keeps the saved conversation of the session. For Claude that is Claude Code's transcript written from that folder, which is where Claude looks for it. When both are there the session is resumed. When the folder is gone Alondra recreates it from the task's branch, from the remote branch when only that is left, or from the task's base when the branch is gone everywhere, and the task goes on in a new session; when that launch moves the task to another account it goes on in the same session instead, because the accounts share Claude's history and its transcript is still there. When the transcript is gone the task goes on in a new session too. A new session starts with a handover: the approved plan, the branch, the open pull requests, the file of the task's records, which holds the mission, the node's last message and the instruction to look at the uncommitted work before anything else; then it gets the input the task was going on with, once. The task's line says why it has a new session. This runs on every launch, including the takeover after a restart and "Try again" on an old card, and asks the user nothing. If the daemon stops after recreating the folder and before asking for the new session, the next launch finds the folder and the transcript and resumes the earlier session there, which opens.

## A conversation lost at its provider
<!-- section: session-recovery.lost-conversation-overview explains: session-recovery.lost-conversation -->

Each provider keeps its conversations in its own store, and Alondra asks it before resuming:

| Provider | Proof the conversation is there |
|---|---|
| Claude | Claude Code's transcript of the session is in the profile it reads, recorded for the worktree |
| Codex | Codex answers with the rollout file of the thread, recorded for the worktree |
| Antigravity | agy lists the session among those it keeps |

When the provider says the conversation is gone, no host is started to resume it: retrying cannot bring a conversation back. The task goes on at once in a new session of the same provider, account and model, in the same worktree, on the same branch and with the same pull requests, from the same handover. Nothing in the worktree is touched, so no uncommitted work is lost, and the user sees no card. When agy offers no list, the host asks it to resume and, if agy refuses, starts the new session from the same handover. When the provider cannot tell, because asking it failed, the session resumes as before.

## A session that does not open
<!-- section: session-recovery.never-starts-overview explains: session-recovery.never-starts -->

A host can still end before its session opens. It then records why, as a typed fact: the startup failure reason Claude's SDK gives, the error code agy or Codex answers the resume with, or, when the provider gives none, the exit status or signal of the process. Alondra decides on that cause alone and never reads the text of an error; only a work folder that cannot be used, or a session that never ran a turn, is replaced by a new host after a wait, bounded like any host replacement.

| Cause | What Alondra does |
|---|---|
| The provider refused to resume the session (`worktree_resume_refused`, `worktree_unverified`, `session_held_by_background`, agy's -32603) | A new session with the handover, without a card |
| The work folder cannot be used (`cwd_unavailable`) | The launch check runs again: the folder is recreated and a new session starts |
| A cause the user fixes outside Alondra (sign-in, organization, installation, settings, proxy, temporary folder, or a reason this version does not know) | A card that names it, with "Try again" and "Cancel the task" |
| No cause from the provider while resuming | A new session with the handover, without a card |
| No cause from the provider in a new session | A card with the exit status or signal, offering another signed-in account of the same provider or cancelling, never "Try again" |

A signed-out account keeps its own card, a full disk waits for room, and a folder git cannot recreate gets a card with git's error. Hosts Alondra ends itself (a restart, a pause for memory, a stop) are no failure. A new session asked for because the earlier one cannot open, and cancelled before any host starts, gets a card with the real cause and the same two ways out; Alondra does not ask again on its own, and a later launch asks again for a new session with the same cause and never resumes the one that cannot open.

## Cards left by earlier versions
<!-- section: session-recovery.old-cards-overview explains: session-recovery.old-cards -->

Tasks already stopped on an "Alondra could not resume its session" card keep that card after the update. Answering "Try again" on it now runs the same check, so a task whose folder was deleted gets it back from its branch, and a task whose conversation is gone goes on in a new session that gets its pending input once. A "Claude does not start even in a new session" card of the previous version stays open with its options.

## What session recovery may reach
<!-- section: session-recovery.boundary-overview explains: session-recovery.boundary, boundary:session-recovery -->

The decision and its causes are domain records. The caller reads the disk, runs git, asks the provider about its conversation and starts hosts and sessions through the ports it already has; the decision itself starts no program, opens no connection and starts no thread.
