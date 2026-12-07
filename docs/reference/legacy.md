# The rest of the repository

How the files no component owns are validated, and how a pull request is checked. The specs under
`specs/legacy/` are the source of truth; where this page disagrees with one, the spec wins.

## What the rest owns and depends on
<!-- section: legacy.boundary-overview explains: legacy.boundary, decision:rest-owner-names-its-dependencies -->

The component `legacy` owns every file of the repository that no other component owns. Since each
Bazel package became a generated component, that is the root package: the files of every folder
without a BUILD file of its own, such as the documentation, the plugins and the Makefile, and a new
package until the generator runs again. It has no `owns` patterns and names no dependency, so a
change to another component's files no longer makes its suite stale. Its one suite, `checks`, runs
the tests of the root package, the check of the pull request workflow and the check of the list of
manual tests; it reads the workflow and the BUILD files as inputs. Only generated files are
ignored: the lock files. `Cargo.toml` and `version.bzl` are part of the rest, so a version bump
runs its suite like any other change.

## Every package runs its own tests
<!-- section: legacy.all-tests-overview explains: legacy.all-tests, decision:each-bazel-package-is-a-component -->

No suite runs `bazelisk test //...` any more. Each generated component runs
`bazelisk test //<package>:all`, which leaves out a test tagged `manual` in its BUILD file. That tag
is for a test that needs a real machine, an account or a release. The tests tagged `manual` are kept
in a list beside the test that checks it, so a new one shows up in the pull request that tags it.

## The pull request check
<!-- section: legacy.pull-request-check-overview explains: legacy.pull-request-check, decision:ci-builds-the-spec-validator-from-the-pull-request -->

GitHub requires one job, `CI`, before a pull request merges into main. It builds `alondra-spec` with
bazelisk and the `ci` configuration from the pull request's own tree, at the Rust version the
repository's Bazel configuration pins, and runs `alondra-spec validate`.
That command runs no test and writes nothing: it passes only when every suite and judgment the specs
list is recorded as valid for the tree. Nothing of musts is downloaded or run. The job reads the
repository and nothing else: no secret, no publication.
