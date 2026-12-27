+++
title = "The reviewer decides the commands a Codex node hands to Alondra"
component = "node-environment"
+++

## Context

A Codex node runs its commands under a permission profile, and Codex's automatic reviewer decides the ones that need more. The commands it hands to Alondra with run_command, and the suites it starts with spec_run, run in Alondra's own process, without that profile, and Codex approved those two tools by itself. The four commands the profile stops (writing in .claude, in .mcp.json and outside the worktree, and reaching the network) ran when they were handed to Alondra, and the reviewer was never asked. Builds and git push need the network and folders outside the worktree, so they depend on this way.

## Decision

Codex asks its automatic reviewer before each call of run_command and spec_run, and Alondra gets the call only once it is approved. The reviewer reads the exact programs and arguments, and the description of the tool says they run without the node's limits. An approved command runs as before. Every other tool of Alondra stays approved, because none of them runs a program of the worktree.

Two other ways were discarded. Running the handed commands under the node's profile stops the builds: Bazel starts a sandbox for each action and macOS refuses one inside another, and git push needs the network. A list of programs that need no review would have Alondra decide on the text of a command, which it never does.

## Consequences

Each call costs one short reading by the reviewer, whatever its number of commands. A refused call starts nothing, and the node reads why. The reviewer judges the command, not all the code it runs: an approved build can still write where the node cannot, as an approved command of its own can. Claude and Antigravity nodes do not change. A node opened by an earlier version keeps its configuration until it is started again.

## Confirmation

The scenarios of "node-environment.codex-permissions", and the check with the real Codex under tests/native/codex.
