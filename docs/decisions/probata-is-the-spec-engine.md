+++
id = "probata-is-the-spec-engine"
title = "Probata is the spec engine; Alondra keeps the workflow around it"
status = "accepted"
date = "2026-12-13"
supersedes = []
superseded_by = ""
+++

## Context

Alondra grew its own spec engine (`crates/spec-engine`) and wrote its specs in a subset of Gherkin. The language and the engine were then extracted into Probata (github.com/bitomule/probata), an open spec tool, so that any project and any client can use them without Alondra. Keeping two engines would split every improvement in two.

## Decision

Alondra's spec engine is Probata, linked as a Rust library at a pinned release. Probata owns the protocol and the engine: the format of specs (Gherkin since Probata 0.5.0), reading and checking specs, the links from tests and code, fingerprints, the ledger and how clones share it, and the listing of what is left to validate, run or judge. Alondra owns the workflow around it: who proposes and approves specs, task stages and independent validation, the delivery gate, cards and screens, and the `alondra spec` commands agents and continuous integration call.

A project chooses its engine in `alondra.toml` with `[specs] engine`, `alondra` by default. Probata reads Gherkin, so the `.feature` files a project already has stay; moving a project to Probata adds the method each scenario is proven by and takes its boundaries and decisions to where Probata reads them. Alondra's own engine stays only until every project that uses it has migrated, and is then removed.

## Consequences

What Alondra's engine does and Probata does not yet do is added to Probata first, never to Alondra's engine. A Probata release that changes the ledger or the language reaches a project only when Alondra moves its pin. During the transition a repository is read by exactly one engine, never both.

## Confirmation

`spec-cli.probata-projects` and `spec-engine.settings`.
