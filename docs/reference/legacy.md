# The rest of the repository

How the files no component owns yet are validated, and how a pull request is checked. The specs
under `specs/legacy/` are the source of truth; where this page disagrees with one, the spec wins.

## What the rest owns and depends on
<!-- section: legacy.boundary-overview explains: legacy.boundary, decision:one-component-owns-the-rest -->

The component `legacy` owns every file of the repository that no other component owns. It has no
`owns` patterns: as other components are carved out of it, it shrinks without changing. It names no
dependency, because the owner of the rest already depends on every other component. Only generated
files are ignored: lock files and musts' own folder. `Cargo.toml` and `version.bzl` are part of the
rest, so a version bump runs its suite like any other change.

## One suite runs every test
<!-- section: legacy.all-tests-overview explains: legacy.all-tests, decision:the-rest-runs-every-test -->

The suite `all-tests` is `bazelisk test //...`: every test of the repository, and every target
built along the way. No target is named or left out by hand. A test that must not run there, because
it needs a real machine, an account or a release, carries the tag `manual` in its BUILD file. The
tests tagged `manual` are kept in a list beside the test that checks it, so a new one shows up in the
pull request that tags it.

## The pull request check
<!-- section: legacy.pull-request-check-overview explains: legacy.pull-request-check, decision:ci-builds-the-spec-validator-from-the-pull-request -->

GitHub requires one job, `CI`, before a pull request merges into main. It builds `alondra-spec` with
bazelisk and the `ci` configuration from the pull request's own tree, at the Rust version the
repository's Bazel configuration pins, and runs `alondra-spec validate`.
That command runs no test and writes nothing: it passes only when every suite and judgment the specs
list is recorded as valid for the tree. Nothing of musts is downloaded or run. The job reads the
repository and nothing else: no secret, no publication.
