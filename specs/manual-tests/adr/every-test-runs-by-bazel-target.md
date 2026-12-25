+++
title = "Every test target of the repository runs and is recorded on its own, and only a tag leaves one out"
component = "manual-tests"
supersedes = "the-rest-runs-every-test"
+++

## Context

One suite that ran `bazelisk test //...` for the component that owned the rest of the repository made every change reopen the whole repository's validation, and two pull requests with no code in common collided on the record of that one suite. Probata records a result for each Bazel test target with the fingerprint Bazel computes for it and what it depends on.

## Decision

No component owns the rest of the repository and no suite runs every test. Every Bazel test target is recorded on its own: after a rebase only the targets whose fingerprint changed run again, and a target several rules share runs once. A test that must not run there carries the tag `manual` in its BUILD file, and the tests tagged `manual` are pinned in a list beside the test that compares them.

## Consequences

The result of a test target does not stand in for a spec: a changed file no spec covers is refused by the delivery, by continuous integration and by a release, as `every-changed-file-has-a-spec` says.

## Confirmation

The test that compares the `manual` tags with the pinned list, and the Bazel extension's record of one result per target.
