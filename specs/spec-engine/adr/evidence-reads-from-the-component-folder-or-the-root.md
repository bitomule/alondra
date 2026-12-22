+++
id = "evidence-reads-from-the-component-folder-or-the-root"
title = "An evidence pattern matches from the component's folder or from the root"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

Every path pattern of the engine was read from the root of the repository. Plans keep the captures of a judged scenario next to its spec, in `specs/<component>/captures/`, and write `@evidence:captures/*.png`. That pattern matched nothing, so the captures counted as files of the folder no tag cites: the engine refused the project with `uncited_part` and the delivery card said the specs could not be read. Existing specs already write evidence patterns from the root, here and in other repositories that use the engine.

## Decision

A path matches an `@evidence:` pattern when the pattern matches it from the root, or when the path lies in the folder of the scenario's component and the pattern matches what follows that folder. The scenario's evidence is the union of both, each file once, in path order. Only evidence patterns read this way; the patterns of boundaries and suites stay relative to the root. The user chose this on 2026-11-30 over reading only from the folder or keeping the root with an earlier warning.

## Consequences

A pattern written next to its spec works as plans already write it, and every pattern written from the root keeps its meaning, so no existing spec changes. A pattern could match files in both places; both are evidence of the judgment, which is what its author asked for. The folder of another component is never read through a relative pattern.

## Confirmation

`spec-engine.evidence`.
