+++
id = "a-session-resumes-only-on-proof-of-its-conversation"
title = "A session resumes only when its provider proves its conversation is there"
status = "accepted"
date = "2026-12-03"
supersedes = []
superseded_by = ""
+++

## Context

Two tasks stopped because Claude Code no longer had the saved conversation of their sessions. Alondra already knew it: each time it went to resume, it logged that Claude Code's transcript of the session was not found. It resumed anyway. The host refused the input twice, a new host took its place and refused it again, and after four hosts in a row the task waited for the user on the card that says Alondra could not resume its session. Trying again from that card resumed the same lost conversation and failed the same way. Each task needed a person to cancel it and continue it in a new task. Codex had the same gap: a thread whose rollout was gone was relaunched without end. Antigravity started a new session by itself, but without the task's records. Starting a session again, retrying it and reading its errors cannot fix a conversation that no longer exists. Only not resuming it can.

## Decision

Before a session is resumed, its provider is asked whether the saved conversation is there, through the same port that already proves it when a task is reopened. It answers with one of three outcomes. Proven: the session resumes. Gone: no host resumes it, and the task goes on at once in a new session of the same provider, account and model, in the same worktree, branch and pull requests. That session starts from the task's records, the approved plan, the last message of the node and the instruction to look at the uncommitted work, and then gets the input the task was going on with. Unknown: the session resumes as before, because the check itself failed.

Each provider proves it from its own store:
- Claude: the transcript in the profile Claude Code reads.
- Codex: Codex's answer about the thread's rollout.
- Antigravity: agy's list of its sessions. When agy offers no list, the host starts the new session from the same records when agy refuses the resume.

A new session that does not start is tried once more after a wait. Then the task waits for the user on the card, and trying again starts another new session. The decision is never read from the text of an error.

## Consequences

A lost conversation costs one new session and no person. The new session does not remember the old conversation; it rebuilds its context from the task's records and the worktree, which are kept whole. The user sees nothing of it unless two new sessions in a row do not start. Hosts that fail while the conversation is there keep their limit and their card, so a crash is still told apart from a lost conversation. Cards an earlier version left open start a new session when tried again. Asking Codex about its thread costs one short call before each resume.

## Confirmation

`session-recovery.lost-conversation` and `session-recovery.boundary`.
