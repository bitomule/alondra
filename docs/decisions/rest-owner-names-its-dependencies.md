+++
id = "rest-owner-names-its-dependencies"
title = "One component may own every file no other component owns, and it depends only on what it names"
status = "accepted"
date = "2026-12-07"
supersedes = ["one-component-owns-the-rest"]
superseded_by = ""
+++

## Context

A repository that adopts specs piece by piece needs every file to have an owner from the first day. Until now the rest owner also depended on every other component, so its suites went stale on nearly every change. Two branches that changed anything wrote the same ledger entry of the rest owner, and that entry was rewritten 47 times in 727 merges in one month. Once the rest is split into real components, most of its code has its own component and its own suite, and that implicit dependency only makes every branch collide.

## Decision

A boundary may set `owns_rest = true`. That component owns every listed file no other component owns, outside the folders of specs, decisions and reference, other than `alondra.toml`, and not matched by an ignore pattern. Naming a file as an input, fixture, test or data is not owning it. At most one component of a project owns the rest. The rest owner depends only on the components its `depends_on` names, like any other component, and any component may depend on it; a cycle through it is a `dependency_cycle` like any other.

## Consequences

In a project with a rest owner no file is uncovered. The rest owner's suites go stale only when a file of the rest, one of its inputs or a component it names changes, so two branches that touch different components no longer share its ledger entry. A component that uses files of the rest says so with `depends_on`. Carving a component out of the rest only adds its boundary; the rest owner's boundary does not change.

## Confirmation

`spec-engine.rest-owner`.
