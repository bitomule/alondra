+++
title = "The pull request check builds the spec validator from the pull request's own tree"
component = "ci"
+++

## Context

The check GitHub requires before merging into main ran a published musts binary pinned by version and hash. Its replacement, `alondra-spec validate`, is part of this repository: a published binary would always lag behind the specs format of the branch it checks, and a branch that changes the spec engine would be checked by the old engine. The repository builds everything with Bazel, and the check follows the same rule rather than keeping a second, cargo-only build alive for it.

## Decision

The job "CI" builds `//crates/alondra:alondra-spec` with bazelisk and the `ci` configuration from the tree of the pull request, and runs `alondra-spec validate` on that same tree. For a branch of this repository the build reads the remote cache, which main fills from the same kind of machine, and never writes to it; when the cache does not answer, it builds without it. A pull request from a fork uses no remote cache. The Bazel version is the one `.bazelversion` names and the Rust version the one the repository's Bazel configuration fixes; the workflow installs no Rust and runs no cargo. Because a Bazel build on an empty runner fetches its toolchains and crates before compiling, the job's time limit is 60 minutes.

## Consequences

A branch that changes the spec engine is checked by its own engine, built the same way as every other build of the repository. The check trusts what the remote cache holds, which only main and the maintainer's Mac write. It downloads Bazel, its toolchains and the crates the target needs, and runs no test: it only reads the ledger the branch committed. The `ci` configuration must keep building `//crates/alondra:alondra-spec` on a Linux runner.

## Confirmation

`ci.pull-request-check`, `ci.buildbuddy` and `spec-cli.boundary`.
