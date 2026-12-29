+++
title = "A node whose Antigravity session cannot be resumed goes on from the task's files, as a new session after a reset does"
component = "antigravity-sessions"
supersedes = "antigravity-handoff-when-resume-fails"
+++

## Context

Decision `antigravity-handoff-when-resume-fails` (27 November) gave a node whose stored `agy` session could not be resumed the same handoff a task carries when it moves to another provider: the task's canonical records and up to 16,000 tokens of its conversation, written inside the handoff itself. The daemon puts that handoff in the host's startup data on every relaunch and adoption, and both the daemon and the host refuse startup data over 64 KiB. On 21 December an Antigravity task with a long history could never start its host again: every launch, and every "Try again", was refused with "private bootstrap capacity". A Claude node that starts a new session after a reset never hits this, because its handoff only names files.

## Decision

The user decided on 21 December 2026 that a node whose Antigravity session cannot be resumed goes on the way a new session after a reset does: Alondra writes the task's records (and its approved plan, when there is one) to the task's folder of Alondra's files and the handoff names those files, with the worktree, the branch, the open pull requests and the end of the assistant's last message. A session that resumes takes no handoff, as before.

## Consequences

The handoff has a bounded size, whatever the length of the task's history, so it always fits the host's startup data. The node reads the parts of its history it needs from the files instead of finding them in its first prompt. The files are written again on every relaunch, in the task's private folder, and go when the task closes.

## Confirmation

`antigravity.sessions/a-session-agy-forgot-starts-with-the-handoff`, `antigravity.sessions/a-large-task-starts-after-agy-forgot` and `antigravity.sessions/the-handoff-files-are-private`.
