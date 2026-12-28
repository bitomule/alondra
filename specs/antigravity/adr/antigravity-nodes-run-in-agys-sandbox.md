+++
title = "A node's agy runs in its sandbox, Alondra answers what the sandbox confines, and leaving it asks the user"
component = "antigravity-sandbox"
+++

## Context

Real `agy` asked a permission for every edit and every command of a node, because it offers no mode
that runs without asking (only `default`, `accept-edits` and `plan`), and Alondra did not recognize
its own tools, which `agy` calls through `call_mcp_tool`. The user wanted nodes to run without
permission prompts, but confined. `agy acp` offers `--sandbox`, which runs commands in a macOS
sandbox, and `--dangerously-skip-permissions`, which approves every request. Measured on agy 1.5.32:
with both flags, a command the model marks `BypassSandbox: true` ran outside the sandbox without any
request and wrote outside the workspace, so skipping permissions defeats the sandbox. Measured on
agy 1.6.1 with an account whose organization forces the sandbox: in an ACP session a sandboxed
command can write only `/tmp`, not the working folder, and neither `--add-dir` nor the session's
extra folders change that, so every command that writes (git add, commit, push, mkdir) leaves the
sandbox. `agy`'s own file tools write the working folder in `accept-edits` mode without asking.

## Decision

A node's `agy` always starts with `--sandbox` and never with `--dangerously-skip-permissions`.
Alondra's default mode and `dontAsk` set agy's `accept-edits` mode. The host answers by itself the
requests the sandbox confines: a `run_command` whose `BypassSandbox` argument is `false`, a file
tool whose every location lies inside the working folder, and Alondra's own tools (`call_mcp_tool`
naming the server `alondra`). Leaving the sandbox (a command marked `BypassSandbox`, a file
elsewhere, any other tool) asks the user with a permission card in the default mode, as the user
decided on 2026-12-21, and is denied without a card in `dontAsk`. A command's card offers "allow
once", "allow in this task" and "deny", as the user decided on 2026-12-21: "allow in this task" uses
the rule Claude nodes already follow (only commands that stay in the task's folders), Alondra keeps
it and answers `agy` "allow once" each time, and never writes a rule into `agy`'s settings. Plan
mode asks for everything. The host decides on agy's typed arguments (`BypassSandbox`, the tool
call's `locations`, `kind`, `name`, `ServerName`), never on a command's text.

The user had also decided, on 2026-12-21, to add the worktree's common git folder to `agy`'s
workspace so that committing works inside the sandbox; measured afterwards, `--add-dir` gives
sandboxed commands no write access, so it is not done.

## Consequences

Nodes on Antigravity edit, read and run read-only commands without cards. Each kind of command that
writes asks once per task. An `agy` that one day offers an `auto` mode is not used in it.

## Confirmation

`antigravity.sandbox`, `antigravity.permissions`, `antigravity.host-opening/starts-agy-acp-and-initializes`.
