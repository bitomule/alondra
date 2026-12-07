+++
id = "generated-boundaries"
title = "A boundary a tool writes names its command and needs no boundary scenario"
status = "accepted"
date = "2026-12-07"
supersedes = []
superseded_by = ""
+++

## Context

The rest of this repository is split into one component per Bazel package, about a hundred of them, written by a tool from the build graph. The engine asks every boundary for a scenario tagged `@boundary:dependencies`, with a test or a judgment behind it. A hundred hand-written scenarios that only restate what the tool wrote would be validated again each time they change, and nobody would read them.

## Decision

A boundary may set `generated` to the command that writes it, a non-empty text. The engine does not ask such a boundary for scenarios tagged `@boundary:`; the spec of the tool that writes it is its promise. Everything else works as for any boundary. The engine never runs the command and knows nothing about what the tool reads: the tool lives in the repository that uses it, never in the engine or in Alondra.

## Consequences

A repository can derive components from what it already declares and keep them current by running one command, with no feature files of their own. A generated boundary edited by hand is overwritten the next time its command runs. A component that needs scenarios of its own is written by hand, without `generated`.

## Confirmation

`spec-engine.generated-boundaries`, `spec-components.generator`.
