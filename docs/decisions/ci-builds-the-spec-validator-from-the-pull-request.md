+++
id = "ci-builds-the-spec-validator-from-the-pull-request"
title = "The pull request check builds the spec validator from the pull request's own tree"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

The check GitHub requires before merging into main ran a published musts binary pinned by version and hash. Its replacement, `alondra-spec validate`, is part of this repository: a published binary would always lag behind the specs format of the branch it checks, and a branch that changes the spec engine would be checked by the old engine.

## Decision

The job "CI" compiles `alondra-spec` with cargo from the tree of the pull request, at a pinned Rust version, and runs `alondra-spec validate` on that same tree. The spec commands live in a small crate that depends on no other crate of the workspace than the spec engine, so the build takes minutes on a Linux runner without Bazel.

## Consequences

A branch that changes the spec engine is checked by its own engine. The check downloads crates from crates.io and nothing else, and runs no test: it only reads the ledger the branch committed. The spec commands crate must keep building with cargo on Linux.

## Confirmation

`legacy.pull-request-check` and `spec-cli.boundary`.
