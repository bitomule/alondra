+++
id = "the-node-veto-runs-in-the-host"
title = "What a node may never run is refused by the host of its harness, from one shared list of cases"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

A node, its subagents and the orchestrator run under the user's account, and an allow rule or the
auto permission mode approves most tool calls without asking anyone. A few calls must be refused
anyway: the CLI commands that act as the user, writes to Alondra's databases, the user's signing
key, other apps' data and walks of the whole disk. Until now the node plugin refused them with a
hook that started the Alondra CLI for every tool call, and the daemon refused the same calls when a
harness asked it for permission. Nodes now run only through Alondra's hosts, and the plugin keeps
no hooks.

## Decision

Each harness's host refuses these calls itself, before the tool runs, with the veto written in
TypeScript. The Claude host does it first, with an in-process PreToolUse callback that covers the
task's agent, its subagents and the orchestrator. Codex and Antigravity follow in their own
phases. The daemon keeps its Rust copy of the rules for the harnesses not yet covered and for hosts
started by older releases; it is removed once every harness is covered and the oldest host the
daemon adopts ships the veto. Both copies are tested against one shared list of cases, with the
exact refusal text of each, so they cannot drift apart. If the check itself fails, the call goes on.
Tools a session must never have, such as CronCreate and ScheduleWakeup, are removed from the
session instead of refused.

## Consequences

No program is started per tool call. A rule changes in both copies and the shared list in one
change until the Rust copy goes. The veto matches text, so a command hidden in a script or a
variable still escapes it; moving the user's signing key out of the nodes' reach is separate work.

## Confirmation

The shared list of cases runs in the TypeScript and Rust test suites, and the host's tests show a
call the auto mode approves being refused before it runs, for a task's agent, a subagent and the
orchestrator.
