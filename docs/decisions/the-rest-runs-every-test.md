+++
id = "the-rest-runs-every-test"
title = "The rest owner's suite runs every test of the repository, and only a tag leaves one out"
status = "superseded"
date = "2026-12-01"
supersedes = []
superseded_by = "each-bazel-package-is-a-component"
+++

## Context

This repository moves its validation from musts to specs. musts ran 99 checks that named 187 Bazel targets by hand, and a test nobody added to a check never ran. The component that owns the rest of the repository needs one suite that runs what musts ran, without a hand-written list that drifts from the build.

## Decision

The suite "all-tests" of the rest owner "legacy" is exactly `bazelisk test //...`. It names no target and leaves none out. A test that must not run there (it needs a real machine, an account or a release) carries the tag `manual` in its BUILD file, which Bazel leaves out of `//...`. The tests tagged `manual` are pinned in a list beside the test that compares them, so tagging another one changes that list in the same pull request.

## Consequences

Every new test runs as soon as it exists, with no list to update. The suite runs on nearly every change, which the Bazel cache keeps cheap: only what the change affects runs again. `//...` also builds every target that is not tagged `manual`, the apps included. Leaving a test out is a visible change to the pinned list that a reviewer sees.

## Confirmation

`legacy.all-tests`.
