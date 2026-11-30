# Coverage of changed files

What the spec engine answers for each file a branch changed, and what Alondra does with that
answer before a delivery goes out. The specs under `specs/spec-engine/coverage.feature` and
`specs/task-flow/uncovered-files.feature` are the source of truth; where this page disagrees with
one, the spec wins.

## Covered, ignored or uncovered
<!-- section: spec-engine.coverage-overview explains: spec-engine.coverage, decision:every-changed-file-has-a-spec -->

Each changed path gets one of three answers. It is covered when a component's boundary names it in
any way: what it owns, its inputs, data, fixtures, the tests of its suites or its surface snapshot.
The specs, decisions and reference folders and `alondra.toml` itself are always covered. It is
ignored when nothing names it and a pattern of `ignore` in the `[specs]` table of `alondra.toml`
matches it; that list is for generated files and records nobody writes by hand, such as
`.musts/**` or `Cargo.lock`. A boundary wins over the ignore list. Everything else is uncovered: no
spec says what it does. Ignore patterns are the same patterns boundaries use, from the root of the
repository, so `Cargo.lock` matches only the file at the root.

## A delivery with uncovered files does not go out
<!-- section: task-flow.uncovered-files-overview explains: task-flow.uncovered-files, decision:every-changed-file-has-a-spec -->

Before a final result with a pull request is presented, Alondra classifies every file its commit
changed from its base. If any is uncovered, the result is refused with `files_without_spec`, naming
up to twenty of them and how many more. The agent covers each file in a component's boundary, with
the scenarios that say what it does, or adds it to the ignore list when it is generated. Both are
changes of specs, so the user approves them on a plan's card like any other. The check applies to
every task of a project with specs, with or without stages and with or without approved specs.
A project without `alondra.toml` is not checked.
