# Session recovery

How a task goes on when the saved conversation of its session is gone. The specs under
`specs/session-recovery/` are the source of truth; where this page disagrees with one, the spec
wins.

## When a session resumes and when a new one starts
<!-- section: session-recovery.overview explains: session-recovery.lost-conversation, boundary:session-recovery, decision:a-session-resumes-only-on-proof-of-its-conversation -->

A node's session lives in its provider's own store: Claude Code's transcript, Codex's rollout of
the thread, agy's session. When a host ends and Alondra takes the task over, after a restart, a
crash, a refused input or a user's «Try again», it first asks the provider whether that saved
conversation is still there.

When the provider proves it is there, the host resumes the same session, as before. When the
provider says it is gone, no host is started to resume it: retrying cannot bring a conversation
back. The task goes on at once in a new session of the same provider, account and model, in the
same worktree, on the same branch and with the same pull requests. The new session starts from
what Alondra writes. The task's record and the approved plan go to files in the task's folder of
Alondra's home, and the first input names the worktree, branch and pull requests, carries the
node's last message, and tells it to look at the uncommitted work before anything else. Then it
gets the input the task was going on with, such as an answer of the user. Nothing in the worktree
is touched, so no uncommitted work is lost. The user sees no card and gets no notification.

When the provider cannot tell, because asking it failed, the session resumes as before. A host
that fails while the conversation is there is replaced up to four times in a row and then the task
waits on the card that says Alondra could not resume its session.

A new session that does not start is tried once more, at least 10 seconds later. When that one
does not start either, the task waits for the user on the same card. Its body says the saved
conversation was gone and two new sessions did not start, with the reason. «Try again» starts
another new session, never the lost one. A card left open by an earlier version does the same
when the conversation of its task is gone.

Each provider proves its conversation from its own store:

| Provider | Proof the conversation is there |
|---|---|
| Claude | Claude Code's transcript of the session is in the profile it reads, recorded for the worktree |
| Codex | Codex answers with the rollout file of the thread, recorded for the worktree |
| Antigravity | agy lists the session among those it keeps |

When agy offers no list, the host asks it to resume. If agy refuses, the host starts the new
session from the same records.
