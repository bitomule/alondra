# The rest of the repository

How the files no component owns yet are validated, and how a pull request is checked. The specs
under `specs/legacy/` are the source of truth; where this page disagrees with one, the spec wins.

## What the rest owns and depends on
<!-- section: legacy.boundary-overview explains: legacy.boundary, decision:one-component-owns-the-rest -->

The component `legacy` owns every file of the repository that no other component owns. It has no
`owns` patterns: as other components are carved out of it, it shrinks without changing. It names no
dependency, because the owner of the rest already depends on every other component. Only generated
files are ignored: the lock files. `Cargo.toml` and `version.bzl` are part of the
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

## What a workflow may do
<!-- section: legacy.workflow-policy-overview explains: legacy.workflow-policy, decision:ci-secrets-live-in-protected-environments -->

A test reads every workflow and composite action of the repository and refuses the ones that could
leak a secret. A job uses a secret only when it names the environment `release` or `cache-warm`,
which GitHub gives only to the branches and tags each accepts. The triggers `pull_request_target`
and `workflow_run` are refused, because they run with the repository's rights on somebody else's
code. Every action is pinned to a full commit. Every workflow declares read-only permissions, and
only a job in `release` may add a write permission, by name.

The workflows, the release scripts, the CI tools and the files that choose Bazel and its
dependencies have a code owner in `.github/CODEOWNERS`.

## Pinned developer tools
<!-- section: legacy.pinned-tools-overview explains: legacy.pinned-tools, decision:pinned-tools-live-in-one-mac-cache -->

The repository pins the developer tools it needs (today `simpool`) by URL and SHA-256 in
`bazel/env/pins.json`. Each pinned version is prepared once for the whole Mac, in
`~/Library/Caches/alondra/tools/<tool>/<sha256>/<tool>`, and every checkout and worktree that pins
the same version uses that copy. Preparing is an explicit step, `make tools`
(`bazel/env/ensure.sh`), which the Bazel wrapper also runs before each Bazel command of the
checkout: it runs Bazel only for a version the cache does not hold, and keeps the built file only
when its SHA-256 is the pinned one. The launcher Bazel installs into `~/.local/bin` never builds:
inside a repository that pins the tool it runs the prepared copy at once, or ends with one line
that says to run `make tools`, and it never falls back to a copy on PATH there. Outside such a
repository it runs the next copy on PATH.

## How a release goes from GitHub Actions to the Mac
<!-- section: legacy.release-from-ci-overview explains: legacy.release-from-ci, decision:ci-signs-and-the-mac-publishes -->

A release starts in GitHub Actions and ends on the maintainer's Mac. The maintainer dispatches the
workflow `Release` on `main` with a version; its job waits for the maintainer's approval of the
`release` environment. It refuses a commit the spec ledger does not validate, or whose Cargo version
is not the one asked for, without running the suites again. It builds what a release ships, signs
it from a keychain created for that job alone, sends the signed binaries of each target to Apple's
notary service with an App Store Connect API key, and uploads the archives and `manifest.json` (the
source commit, each archive's sha256, whether it was notarized) to a draft release of the tap. A
draft is not public. The job never tags, never publishes and never writes the formula.

On the Mac, `deploy/brew/release.sh <version> --from-draft` downloads the draft's archives, checks
them against its manifest and the commit the clean checkout is at, runs the end-to-end tests and the
upgrade rehearsal on them, tags that commit and publishes the draft and the formula. It never signs
or builds what it publishes. A release prepared only on the Mac, as before, still works, and is
notarized when the API key is present.

`--dry-run` goes through every step but the upload and reports the seconds of each. A pull request
that changes the release runs it without secrets, with an ad hoc signature; a dispatch on `main`
runs it with the real identity and the notary service.
