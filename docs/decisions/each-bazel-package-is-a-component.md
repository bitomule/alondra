+++
id = "each-bazel-package-is-a-component"
title = "Each Bazel package outside the hand-written components is a generated component that runs its own tests"
status = "accepted"
date = "2026-12-07"
supersedes = ["the-rest-runs-every-test"]
superseded_by = ""
+++

## Context

The rest owner `legacy` ran `bazelisk test //...` and depended on every component, so almost every pull request changed its one ledger entry and two pull requests open at once collided there. Bazel already knows which package each file belongs to and which packages the tests of each package read, so the components and their dependencies can be derived instead of designed by hand.

## Decision

`make spec-components` runs a generator kept in `tools/specs/`. It reads the Bazel graph and writes a generated boundary, `specs/pkg-<package path>/boundary.toml`, for every Bazel package except the root that has at least one file in the rest. The component owns every file of its package, those a hand-written component also owns included, and none of its subpackages. It depends on the components that own the files its tests read: generated ones, hand-written components that own a whole package, and `legacy` for the root package. Its one suite runs `bazelisk test //<package>:all`; a package without tests has no suite. Tests that read the whole repository go in a component of their own per package, `pkg-<package path>-whole-repo`, which depends on every component that is not another such one. Packages whose tests read each other become one component. The root package, whose files are those of every folder without a BUILD file of its own, stays in `legacy`, which keeps only its own checks. The generated boundaries are committed; the generator runs on a developer's machine, never in the engine, in Alondra or in CI. A test that must not run (it needs a real machine, an account or a release) still carries the tag `manual`, which `:all` leaves out, and the tagged tests stay pinned in a list.

## Consequences

Two pull requests share a suite entry only when they touch the same package or something its tests read. The suites of all generated components together run what `//...` ran, minus the tests of packages that hand-written components own entirely, which their own suites cover. A new package belongs to `legacy` until the generator runs again, and a changed BUILD dependency is reflected only after it runs again. The tests that read the whole repository still go stale on every change, but they are a few targets instead of every test.

## Confirmation

`spec-components.generator`, `legacy.boundary`, `legacy.all-tests`.
