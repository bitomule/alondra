+++
title = "Codex is accepted from a minimum version, and the catalog marks the ones that fail"
component = "program-updates"
+++

## Context

Alondra ran only Codex 0.163.0. Homebrew installs only the newest one, so a user who updated Codex for any reason lost it in Alondra until the next release of Alondra.

## Decision

Alondra accepts Codex 0.163.0 and every later version. Alondra is tried with the newest Codex before publishing the release that changes this. A version found to fail is added to the catalog of the public repository, which every Mac reads without a release: it is no longer offered, and whoever has it is warned. A mark never stops a task, because a mistake in the catalog would stop every Mac.

## Consequences

A Codex that has just come out can fail in Alondra until it is marked. The minimum is raised only when Alondra needs something an old version lacks.

## Confirmation

"program-updates.codex-versions" and "program-updates.versions/failing-version-installed".
