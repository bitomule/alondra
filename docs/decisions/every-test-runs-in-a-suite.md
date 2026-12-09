+++
id = "every-test-runs-in-a-suite"
title = "Every test runs in a suite before a merge, and a test the default run leaves out must be named by one"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

The suite "all-tests" runs "bazelisk test //...", which skips the targets tagged "manual". Sixteen tests carried that tag and nothing ran them before a merge: two ran only when a release was published. On December 7, 2026 a pull request validated green broke one of them, the break was found while publishing 0.3.86 and the pull request had to be reverted. The specs could not see it, because a test that no suite runs is invisible to them.

## Decision

This repository lists the tests its default run leaves out in one committed file, "tools/tests/manual_tests.txt", which a test of "//..." keeps equal to the targets tagged "manual". A separate suite, "opt-in" of "legacy", runs exactly the tests on that list, in its order. The list is the repository's, not Alondra configuration: "alondra.toml" does not name it and the spec engine does not read it. Tests that start real agent hosts, real daemons or only print measurements are removed or turned into tools instead of being tagged "manual": the release names no test of its own.

## Consequences

A test tagged "manual" now costs every validation of the rest owner its run time, so the tag is kept for tests that need a real native CLI or a long build fixture. The sandbox journeys stop being tests and start with "bazelisk run". The engine never runs anything, never asks the build tool which tests it skips and knows nothing of the list: the repository keeps the list in step with its build, and the suite "opt-in" in step with the list.

## Confirmation

The list of manual tests equals the targets tagged "manual" (legacy.all-tests/manual-tests-are-listed), and the suite "opt-in" runs exactly that list (legacy.all-tests/opt-in-suite-runs-the-list), so a test tagged "manual" that no suite runs fails a check of "//...".
