+++
title = "Clippy leaves the tests and is one check of its own that requires only the forbidden methods"
component = "ci"
+++

## Context

Every build and test ran clippy over what it compiled. In 36 hours on the maintainer's Mac clippy took 26,500 CPU seconds, almost as much as compiling (28,300). The full lint (every clippy group, rustc warnings as errors) still reports hundreds of warnings, and the maintainer decided on 2026-12-23 not to spend more on fixing them.

## Decision

`build` and `test` run no clippy. `--config=lint` runs it requiring only `clippy::disallowed_methods`. One check of the spec ledger builds every Rust target that way, and the `ci` and `release` configurations include it. `--config=clippy` keeps reporting the full lint and is required nowhere.

## Consequences

A forbidden method no longer fails the test run of the node that wrote it: it fails the lint check of the round, before the change can merge. Full lint warnings are visible only to whoever asks for them, and new ones can enter.

## Confirmation

The check and the tests of `ci.forbidden-methods`.
