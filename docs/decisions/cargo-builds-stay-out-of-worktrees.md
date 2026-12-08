+++
id = "cargo-builds-stay-out-of-worktrees"
title = "The repository's own agent settings refuse cargo builds and remove a cargo target folder"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

This repository builds and tests only through Bazel, and its agent instructions forbid cargo
builds. The rule was prose only: an agent still ran cargo in two task worktrees and left `target`
folders of 5.3 GB and 0.7 GB on the internal disk.

## Decision

The rule is enforced by the repository itself, in the Claude Code settings it commits
(`.claude/settings.json`), not by Alondra: other projects build with cargo, so Alondra keeps no
cargo rule of its own. A hook before each shell command refuses a cargo command that compiles
(`build`, `check`, `test`, `run`, `clippy`, `bench`, `doc`, `rustc`, `install`, `fix`) and says
which Bazel command to use. A hook after each shell command removes a cargo `target` folder git does
not track beside any tracked `Cargo.toml` and tells the agent the size it freed.

## Consequences

Any Claude Code session in a checkout of this repository, a task's node or the maintainer's own,
gets the same refusal. Cargo commands that do not compile (`metadata`, `tree`, `update`) still run.
An agent provider that does not read Claude Code settings is not covered by the hooks; the
instructions still forbid cargo there.

## Confirmation

`legacy.cargo-target`.
