+++
id = "one-component-owns-the-rest"
title = "One component may own every file no other component owns"
status = "superseded"
date = "2026-11-30"
supersedes = []
superseded_by = "rest-owner-names-its-dependencies"
+++

## Context

A repository that already validates its work another way cannot write a component for every part of its code at once. Until each part has one, every delivery that touches code no boundary names is refused for files without a spec, and listing every path of the repository in one boundary by hand would have to be edited each time a real component is carved out.

## Decision

A boundary may set `owns_rest = true`. That component owns every listed file no other component owns, outside the folders of specs, decisions and reference, other than `alondra.toml`, and not matched by an ignore pattern. Naming a file as an input, fixture, test or data is not owning it. At most one component of a project owns the rest. The rest owner depends on every other component, so its suites go stale when any owned file changes, and no component may depend on it.

## Consequences

In a project with a rest owner no file is uncovered. The rest owner's suites run again on nearly every change, which suits a suite that runs the whole test command of the repository behind a build cache. Two branches that both change files almost always rewrite the same ledger entry of the rest owner, so they conflict there and the second validates again after the first merges. Carving a component out of the rest only adds its boundary; the rest owner's boundary does not change.

## Confirmation

`spec-engine.rest-owner`.
