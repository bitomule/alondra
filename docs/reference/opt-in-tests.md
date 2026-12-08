# Tests the default run leaves out

How a project makes sure a test its build tool skips by default still runs before a merge. The spec
`spec-engine.opt-in-tests` is the source of truth; where this page disagrees with it, the spec wins.

## Every skipped test is named by a suite
<!-- section: spec-engine.opt-in-tests-overview explains: spec-engine.opt-in-tests, decision:every-test-runs-in-a-suite -->

A build tool can leave tests out of its default run: Bazel skips the targets tagged `manual` in
`//...`. Such a test runs only when something names it. A project lists those tests in one committed
file and names it in `alondra.toml` as `[specs] opt_in_tests`: one test per line, with blank lines
and lines starting with `#` ignored. Validation checks that each listed test appears, exactly as
written, among the arguments of some suite's `run`. One that no suite runs is the problem
`opt_in_test_in_no_suite`, at its line of the list, so `alondra spec validate` exits 2 and the
continuous integration check fails. The engine only reads the list: keeping it equal to what the
build tool skips is the project's job, done in this repository by a test of `//...`.
