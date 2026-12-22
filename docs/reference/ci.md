# CI and releases

How a pull request is checked and how a release goes from GitHub Actions to the Mac. The specs under
`specs/ci/` are the source of truth; where this page disagrees with one, the spec wins.

## The pull request check
<!-- section: ci.pull-request-check-overview explains: ci.pull-request-check, decision:ci-builds-the-spec-validator-from-the-pull-request -->

GitHub requires one job, `CI`, before a pull request merges into main. It builds `alondra-spec` with
bazelisk and the `ci` configuration from the pull request's own tree, at the Rust version the
repository's Bazel configuration pins, and runs `alondra-spec validate`.
That command runs no test and writes nothing: it passes only when every suite and judgment the specs
list is recorded as valid for the tree. Nothing of musts is downloaded or run. The job reads the
repository and nothing else: no secret, no publication.

The `ci` and `release` configurations set `--lockfile_mode=error`: a dependency change that does not
commit its `MODULE.bazel.lock` ends that build with an error. A local build updates the lock.

Raising the version reopens no result: the files that hold it count for no check. The commit of
Probata the code builds on is pinned in the manifest of each crate that uses it, so changing it
validates those crates' specs again.

## What a workflow may do
<!-- section: ci.workflow-policy-overview explains: ci.workflow-policy, decision:ci-secrets-live-in-protected-environments -->

A test reads every workflow and composite action of the repository and refuses the ones that could
leak a secret. A job uses a secret only when it names the environment `release` or `cache-warm`,
which GitHub gives only to the branches and tags each accepts. The triggers `pull_request_target`
and `workflow_run` are refused, because they run with the repository's rights on somebody else's
code. Every action is pinned to a full commit. Every workflow declares read-only permissions, and
only a job in `release` may add a write permission, by name.

The workflows, the release scripts, the CI tools and the files that choose Bazel and its
dependencies have a code owner in `.github/CODEOWNERS`.

## How a release goes from GitHub Actions to the Mac
<!-- section: ci.release-from-ci-overview explains: ci.release-from-ci, decision:ci-signs-and-the-mac-publishes -->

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
