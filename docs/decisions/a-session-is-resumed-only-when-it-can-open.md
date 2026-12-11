+++
id = "a-session-is-resumed-only-when-it-can-open"
title = "A session is resumed only when its folder and transcript are there, and an open task's folder is locked"
status = "accepted"
date = "2026-12-07"
supersedes = []
superseded_by = ""
+++

## Context

Alondra decided to resume a task's session from its own records alone. When a cleanup tool outside Alondra removed the worktree of a paused task, every new host started Claude in a folder that no longer existed and ended before Claude said anything. After four hosts a card offered "Try again", which ran exactly the same launch and failed the same way, so the card came back again and again. Claude Code finds a session's transcript by the folder it was written from, so a missing folder also hides an existing transcript. A session Claude never starts in, with folder and transcript present, ended on the same card.

## Decision

Before every host launch Alondra checks, as facts, that the task's folder exists and that the transcript of its session was written from that folder. It resumes only when both hold. A missing folder is recreated from the task's branch (local, then remote), or from its base when the branch is gone. A missing folder or transcript, or four hosts in a row in which Claude never started in the resumed session, start a new session with a handover of mission, approved plan, branch and pull requests, recorded with a typed cause. A card reaches the user only when a new session does not start either, or git cannot recreate the folder; it names that cause and never offers to try the same thing again. While a task is open its worktree is locked in git, so a forced `git worktree remove` or a prune refuses it; ending the task unlocks it.

## Consequences

A deleted folder or transcript costs the task its conversation but not its work, and nobody is asked. The lock adds one git call when a worktree is made, recreated or released, and one per open task when the daemon starts. A removal with `--force` twice or `rm` still deletes the folder; the launch check recovers it. Cards written by the previous version keep their "Try again", which now runs the check and recovers the task.

## Confirmation

`session-recovery.launch-check`, `session-recovery.never-starts`, `session-recovery.old-cards` and `task-close.open-task-lock`.
