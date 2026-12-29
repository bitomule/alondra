# Coverage of changed files

What the spec engine answers for each file a branch changed, and what Alondra does with that
answer before a delivery goes out. The specs under `specs/spec-engine/coverage.feature`,
`specs/spec-engine/rest-owner.feature`, `specs/task-flow/uncovered-files.feature`,
`specs/spec-cli/changed-files.feature` and `specs/ci/changed-files.feature` are the source
of truth; where this page disagrees with one, the spec wins.

## Covered, ignored or uncovered
<!-- section: spec-engine-coverage.coverage-overview explains: spec-engine-coverage.coverage, decision:every-changed-file-has-a-spec -->

Each changed path gets one of three answers. It is covered when a component's boundary names it in
any way: what it owns, its inputs, data, fixtures, the tests of its suites or its surface snapshot.
The specs, decisions and reference folders and `alondra.toml` itself are always covered. It is
ignored when nothing names it and a pattern of `ignore` in the `[specs]` table of `alondra.toml`
matches it; that list is for generated files and records nobody writes by hand, such as
`.musts/**` or `Cargo.lock`. A boundary wins over the ignore list. Everything else is uncovered: no
spec says what it does. Ignore patterns are the same patterns boundaries use, from the root of the
repository, so `Cargo.lock` matches only the file at the root.

## A delivery with uncovered files does not go out
<!-- section: delivery-coverage.uncovered-files-overview explains: delivery-coverage.uncovered-files, decision:every-changed-file-has-a-spec -->

Before a final result with a pull request is presented, Alondra classifies every file its commit
changed from its base. If any is uncovered, the result is refused with `files_without_spec`, naming
up to twenty of them and how many more. The agent covers each file in a component's boundary, with
the scenarios that say what it does, or adds it to the ignore list when it is generated. Both are
changes of specs, so the user approves them on a plan's card like any other. The check applies to
every task of a project with specs, with or without stages and with or without approved specs.
A project without `alondra.toml` is not checked.

## The same rule in the command, in CI and in a release
<!-- section: spec-cli.changed-files-overview explains: spec-cli.changed-files, ci.changed-files, decision:every-changed-file-has-a-spec -->

In a project Probata reads, `alondra spec validate` also lists each changed file no spec covers,
with the same answer as the delivery. A file is covered by a comment in it that names a component
(`implements: billing`) or the rule it tests, by a check that reads it, by a component that exempts
it or by the ignore list. A file a component exempts carries no such comment: the spec commands
[refuse it](exempt-marks.md). Only what changed counts: a file without a spec that nobody touches is
left alone, and whoever touches it adds its spec in the same pull request. A change over many files
has no exception; it is split by component.

The command compares the files as they are now, committed or not, with the point where they leave the
default branch of `origin`, or the commit `--base` names. The pull request check compares with the
main the pull request merges into. A release compares with the previous release, or with the commit
that brought this rule when that is later.

## One component may own the rest
<!-- section: spec-engine-coverage.rest-owner-overview explains: spec-engine-coverage.rest-owner, decision:one-component-owns-the-rest -->

A repository that moves to specs one part at a time can give every file an owner on the first day:
one boundary sets `owns_rest = true`, and that component owns every listed file no other component
owns. The files of the specs, decisions and reference folders, `alondra.toml` and the files an
ignore pattern matches stay out of it, so recording a run never makes the rest owner stale and a
lock file still changes nothing. Owning is what counts: a file another component only names as an
input, fixture, test or data still belongs to the rest. With a rest owner no file is uncovered.

The rest owner depends on every other component. Its suites go stale when a file it owns changes
and when a file any other component owns changes, because the code in the rest usually uses every
other part; a change to a file of the rest that no other component names as an input or as a test of
its suites leaves their suites as they were.
No component may depend on the rest owner, which would be a cycle, and a project has at most one:
a second is refused with `duplicate_rest_owner`. A rest owner regenerates only what its own `owns`
patterns cover, so it can set `owns_rest` and no `owns` at all.

A real component is carved out of the rest by adding its boundary with the files it owns: from then
on those files are covered by it, and the rest owner's boundary does not change.
