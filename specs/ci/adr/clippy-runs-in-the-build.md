+++
id = "clippy-runs-in-the-build"
title = "Clippy is part of the Bazel build, cached, and requires only the forbidden methods"
status = "proposed"
date = "2026-12-23"
supersedes = []
superseded_by = ""
+++

## Context

Every build and test runs clippy over what it compiles. In 36 hours on the maintainer's Mac clippy took 26,500 CPU seconds, almost as much as compiling (28,300). Moving it to a check of its own was measured and turned down by the maintainer: clippy belongs to the Bazel build, set up to reuse its cache.

## Decision

The aspect of rules_rust runs clippy in `build`, and so in `test`, requiring only `clippy::disallowed_methods`. Its actions never compile incrementally and are cached on disk and remotely. No check of the spec ledger runs clippy apart. `--config=clippy` keeps reporting the full lint and is required nowhere.

## Consequences

A forbidden method fails the build or test of the node that wrote it. A target nobody builds is not looked at until somebody does. Every round pays clippy for what it compiles and did not find in a cache: in a round of 5 suites after editing `domain-model`, 212 s with clippy and 179 s without.

## Confirmation

The tests of `ci.forbidden-methods`.
