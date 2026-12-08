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

A project lists the tests its default run leaves out in one committed file, named by "[specs] opt_in_tests" in "alondra.toml". Each listed test must appear, exactly as written, among the arguments of the "run" of some suite. A listed test no suite runs is the problem "opt_in_test_in_no_suite", so validation reports the project unreadable and continuous integration fails. In this repository the list is "tools/tests/manual_tests.txt", which a test of "//..." keeps equal to the targets tagged "manual", and the suite "opt-in" of "legacy" runs all of them. Tests that start real agent hosts, real daemons or only print measurements are removed or turned into tools instead of being tagged "manual": the release names no test of its own.

## Consequences

A test tagged "manual" now costs every validation of the rest owner its run time, so the tag is kept for tests that need a real native CLI or a long build fixture. The sandbox journeys stop being tests and start with "bazelisk run". The engine still never runs anything and never asks the build tool which tests it skips: the project keeps its list in step with its build.

## Confirmation

"alondra spec validate" on a project whose opt-in list names a test no suite runs reports "opt_in_test_in_no_suite" and exits 2; the repository's check of its own specs fails the same way; the list of manual tests equals the targets tagged "manual" and the suite "opt-in" runs exactly that list.
