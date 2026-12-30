+++
title = "CI builds the spec validator from the pull request and runs on Linux the tests nobody has passed"
component = "ci"
+++

## Context

The check of a pull request built the spec validator from the pull request's tree and ran no test: it trusted the ledger. The specs run again only the tests each file declares, so a change broke a test cited by another spec than the one it touched and nobody ran it before it merged. Probata now records a pass per Bazel test target at a fingerprint of its code and everything it depends on, the same on macOS and Linux, and lists the targets without one.

## Decision

The job "CI" builds `//crates/alondra:alondra-spec` with bazelisk and the `ci` configuration from the tree of the pull request and runs `alondra-spec validate` on it. Then it runs on Linux, with Bazel, the tests outside the Apple apps that have no pass at their present fingerprint, plus the private data guards and the tests of code that differs between systems. A pass recorded on macOS counts on Linux. Main does the same and uploads the results to the remote cache. A pull request only reads that cache and the ledger, and writes neither. Tests that need macOS, and for now those that do not compile on Linux, are pinned in two lists; the Mac runs the Apple and macOS ones without a pass before it publishes a release or a beta. The Bazel and Rust versions are the ones the repository fixes; the workflow installs no Rust and runs no cargo. The job's time limit is 60 minutes.

## Consequences

A test is skipped only when that exact code passed it, and the queue shares its passes before it pushes an updated branch so CI does not repeat them. A second push to a pull request runs again what it affects and nobody passed locally, because a pull request cannot write to the shared cache. The check trusts the ledger: whoever can write to the repository can record a false pass.

## Confirmation

`ci.pull-request-check`, `ci.linux-tests`, `ci.mac-tests-before-publishing`, `ci.buildbuddy` and `merge-queue.expired-suites`.
