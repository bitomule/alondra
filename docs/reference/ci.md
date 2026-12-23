# CI and releases

How a pull request is checked and how GitHub Actions makes a release. The specs under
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

## Forbidden methods
<!-- section: ci.forbidden-methods-overview explains: ci.forbidden-methods, decision:clippy-is-its-own-check -->

An ordinary build or test compiles without clippy. One check of the ledger runs
`bazelisk build --config=lint` over every Rust target once per round, and the `ci` and `release`
configurations include `--config=lint`. It requires only that no method of `clippy.toml` is used:
not the rest of clippy, nor a build without rustc warnings. `--config=clippy` reports those and
nothing requires it.

## How GitHub Actions makes a release
<!-- section: ci.release-from-ci-overview explains: ci.release-from-ci, decision:ci-publishes-releases -->

The maintainer dispatches the workflow `Release` on `main` with a version and approves the run in the
`release` environment. One job does the rest. It refuses a commit the validation ledger does not
validate, or whose Cargo version is not the one asked for, without running those checks again. It
builds what a release ships, reading the remote cache when it has a key and never writing to it, signs
it from a keychain created for that job alone and sends the signed binaries to Apple's notary service.
Then it runs the end-to-end tests and the upgrade rehearsal on those archives, without the job's
secrets. Only after that does anything leave the job: the archives and `manifest.json` (the source
commit, each archive's sha256, whether it was notarized) go to a draft release of the tap, the source
commit gets its tag, the draft becomes public and the formula names it.

A run that was cut after the upload is run again: it downloads the uploaded archives, checks them
against their manifest and the commit, tests and rehearses them, and does what was left. It never
builds other bytes for the same version. Run again after a complete release, it changes nothing.

The rehearsal updates the previous release to the new one on homes both releases write inside its own
folder, in a fixed language. `--case live` rehearses on a copy of the real `~/.alondra`; it runs only by
hand and no release waits for it.

`deploy/brew/release.sh <version>` still makes a whole release on the maintainer's Mac, for a day GitHub
cannot. It is notarized when the API key is present.

`--dry-run` goes through every step but the upload, the tag and the publication, and reports the seconds
of each. A pull request that changes the release runs it without secrets, with an ad hoc signature; a
dispatch on `main` runs it with the real identity and the notary service.
