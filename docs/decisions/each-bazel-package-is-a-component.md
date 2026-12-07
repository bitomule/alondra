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

On this repository the tests of most packages read each other through hub packages: every crate test reads `//crates:test_support.rs`, and a census test in the package `crates` reads all 52 crates. Generated components that depended on each other would form one cycle of 65 packages, and because the engine follows `depends_on` transitively, one hub would make nearly every suite stale on any change: the old "run everything" suite again.

## Decision

`make spec-components` runs a generator kept in `tools/specs/`. It reads the Bazel graph and writes a generated boundary, `specs/pkg-<package path>/boundary.toml`, for every Bazel package except the root that has at least one file in the rest. The component owns every file of its package, those a hand-written component also owns included, and none of its subpackages. The files of the generated packages its tests read are its `inputs`: Bazel already gives the whole set of targets a test reads, directly or through others, so the inputs are exact without following anything further. Its `depends_on` names only hand-written components that own a whole package its tests read, and `legacy` when they read the root package. Generated components never depend on each other, so there are no cycles and a change to one package makes stale only the suites of the packages whose tests really read it. Its one suite runs `bazelisk test //<package>:all`; a package without tests has no suite. Tests that read the whole repository go in a component of their own per package, `pkg-<package path>-whole-repo`, which depends on every component that is not another such one. The root package, whose files are those of every folder without a BUILD file of its own, stays in `legacy`, which keeps only its own checks. The generated boundaries are committed; the generator runs on a developer's machine, never in the engine, in Alondra or in CI. A test that must not run (it needs a real machine, an account or a release) still carries the tag `manual`, which `:all` leaves out, and the tagged tests stay pinned in a list.

## Consequences

Two pull requests share a suite entry only when they touch the same package or something its tests read. Measured on this repository, a change to one package makes stale the suites of a median of 10 packages (mean 14) of the 85 that have tests. The suites of all generated components together run what `//...` ran, minus the tests of packages that hand-written components own entirely, which their own suites cover. A new package belongs to `legacy` until the generator runs again, and a changed BUILD dependency is reflected only after it runs again. The tests that read the whole repository still go stale on every change, but they are a few targets instead of every test.

## Confirmation

`spec-components.generator`, `spec-components.boundary`, `legacy.boundary`, `legacy.all-tests`.
