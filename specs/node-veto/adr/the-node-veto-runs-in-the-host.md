+++
title = "What a node may never run is refused by the host of its harness, from one shared list of cases"
component = "node-veto"
+++

## Context

A node, its subagents and the orchestrator run under the user's account, and an allow rule or the
auto permission mode approves most tool calls without asking anyone. A few calls must be refused
anyway: the CLI commands that act as the user, writes to Alondra's databases, the user's signing
key, other apps' data and walks of the whole disk. Until now the node plugin refused them with a
hook that started the Alondra CLI for every tool call, and the daemon refused the same calls when a
harness asked it for permission, with its own copy of the rules. Nodes now run only through
Alondra's hosts, and the plugin keeps no hooks.

## Decision

Each harness's host refuses these calls itself, before the tool runs, with the veto written in
TypeScript. The Claude host does it with an in-process PreToolUse callback that covers the task's
agent, its subagents and the orchestrator; the Codex host with a hook command its session runs; the
Antigravity host when `agy` asks permission for a call. The daemon keeps no copy of the rules, so
it adopts no live host of a release before its harness got the veto: such a host is replaced by one
that resumes the session. Every harness is tested against one shared list of cases, with the exact
refusal text of each. If the check itself fails, the call goes on.
Tools a session must never have, such as CronCreate and ScheduleWakeup, are removed from the
session instead of refused.

## Consequences

A rule changes in one place, with the shared list. A call the veto does not see, because its check
failed or its harness never asked, is refused by nothing else. The veto matches text, so a command
hidden in a script or a variable still escapes it; moving the user's signing key out of the nodes'
reach is separate work.

## Confirmation

The shared list of cases runs in the test suites of the three hosts, a daemon test shows that a host
of a release before the veto is not adopted, and the Claude host's tests show a call the auto mode
approves being refused before it runs, for a task's agent, a subagent and the orchestrator.
