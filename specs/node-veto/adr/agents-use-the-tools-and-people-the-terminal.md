+++
title = "Agents reach Alondra only through its tools, and people through the terminal"
component = "node-veto"
+++

## Context

An agent reached Alondra two ways: its MCP tools and the `alondra` program of the terminal. The same
step existed twice, and a delivery stood still when an agent forgot a command. Since the tools
`spec_validate` and `spec_run` exist and Alondra writes the user's judgments itself, nothing an agent
needs is left only in the terminal.

## Decision

The host of each harness refuses the installed `alondra` and `alondra-spec` to a task's agent, its
subagents and the orchestrator, whole and for every subcommand, by name or by path, inside another
command or handed over with `run_command`. The refusal names the tools to use. The program built from
the worktree and the one of the sandbox run, because an agent that works on Alondra has to try them,
except the four commands that act as the user. `alondra` does not try to find out who started it.

No text Alondra gives an agent names a command of `alondra`. People keep `spec run`, `spec validate`
and `spec lint`. A judgment is recorded only by `record_validation` or by the user's answer to a card,
so `spec record` is gone from both programs. `report-wait` is gone with nothing in its place: the only
waits are the ones the domain holds.

## Consequences

An agent that looks into a fault of the user's Alondra builds the program first. Whoever works without
Alondra records a judgment with `probata judge`; a project of Alondra's own engine has no way to do it
from the terminal. The refusal reads the text of the command, so a script that calls `alondra` inside
escapes it, as it does the other refusals. After the update that brings this, each live session goes
on once on a new host.

## Confirmation

The shared list of cases of `node-veto/refusals`, run by the suites of the three hosts, and
`node-calls/agent-texts`.
