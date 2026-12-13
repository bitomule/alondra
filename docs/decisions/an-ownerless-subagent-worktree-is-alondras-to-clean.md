+++
id = "an-ownerless-subagent-worktree-is-alondras-to-clean"
title = "A subagent worktree nobody owns is Alondra's to clean"
status = "accepted"
date = "2026-12-13"
supersedes = []
superseded_by = ""
+++

## Context

A subagent's isolated worktree with uncommitted files stayed in a project for three weeks. No task held it, and Alondra only releases worktrees of tasks, so nothing would ever look at it.

## Decision

A worktree named "agent-" and an identifier under ".claude/worktrees" of a project Alondra knows is Alondra's to clean once no task holds it, even when Alondra did not start the session that made it. Alondra looks when the daemon starts and when the orchestrator ends a turn. One with nothing unsaved is deleted; one with unsaved work waits for the user's answer on a card. A folder git has locked for someone else is left alone, as is every ownerless folder with another name.

## Consequences

A finished subagent worktree of the user's own Claude Code sessions is cleaned too once it is unlocked: its branch stays, and unsaved work is never deleted without asking. A folder whose lock a dead session left behind stays until the lock is released.

## Confirmation

`task-close.orphan-subagent-worktrees`.
