# Coverage of changed files

What the spec engine answers for each file a branch changed, and what Alondra does with that
answer before a delivery goes out. The specs under `specs/spec-engine/coverage.feature`,
`specs/spec-engine/rest-owner.feature` and `specs/task-flow/uncovered-files.feature` are the source
of truth; where this page disagrees with one, the spec wins.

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

## One component may own the rest
<!-- section: spec-engine.rest-owner-overview explains: spec-engine.rest-owner, decision:rest-owner-names-its-dependencies -->

A repository that moves to specs one part at a time can give every file an owner on the first day:
one boundary sets `owns_rest = true`, and that component owns every listed file no other component
owns. The files of the specs, decisions and reference folders, `alondra.toml` and the files an
ignore pattern matches stay out of it, so recording a run never makes the rest owner stale and a
lock file still changes nothing. Owning is what counts: a file another component only names as an
input, fixture, test or data still belongs to the rest. With a rest owner no file is uncovered.

The rest owner depends only on the components its `depends_on` names, like any other component.
Its suites go stale when a file of the rest, one of its inputs or a component it names changes; a
change to a file another component owns leaves them valid unless it names that component. Any
component may depend on the rest owner, and a cycle through it is a `dependency_cycle` like any
other. A project has at most one rest owner: a second is refused with `duplicate_rest_owner`. A rest
owner regenerates only what its own `owns` patterns cover, so it can set `owns_rest` and no `owns`
at all.

A real component is carved out of the rest by adding its boundary with the files it owns: from then
on those files are covered by it, and the rest owner's boundary does not change.
