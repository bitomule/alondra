# Pull request checks

GitHub Actions runs one job, `CI`, on every pull request to `main`. It certifies that the
validation recorded with the specs covers the pull request's tree. The one test it runs is the
prose-decision guard. Whether `CI`
is required to merge is a branch-protection setting the maintainer decides; this workflow does not
configure it, and it does not change Alondra's merge behavior.

## Decision

CI used to select the affected checks and run them again with Bazel on fresh GitHub runners.
That repeated, slowly and on macOS runners, what the local validation had already proved. CI now
builds `alondra-spec` from the pull request's own tree and runs `alondra-spec validate`: green when
every suite and judgment the specs list is recorded for exactly those files, red naming the ones
that are missing or stale ([the decision](decisions/ci-builds-the-spec-validator-from-the-pull-request.md),
[what the check does](reference/ci.md)).

The evidence is the specs' ledger under `specs/ledger/`, committed with the change. Editing a file
a suite or a judgment reads invalidates its entry, so a green `CI` means the author recorded
passing runs for the tree that is being merged. `[specs] ignore` in `alondra.toml` keeps the lock
files out of every fingerprint, and `exempt` in `specs/ci/pull-request-check.toml` does the same for
`Cargo.toml` and `version.bzl`, so a version bump reopens nothing. The Probata commit is pinned in
each crate that uses it, where changing it reopens that crate's specs.

### Limit

The ledger cannot be verified from outside the author's machine: anyone who can push a branch
can write an entry without having run the suite. `CI` therefore proves the evidence is
present and current, not that it is true. That is acceptable while one developer owns the
repository and runs the suites locally. When other people merge changes, put a real
re-execution back in CI or restrict who can merge.

Tests that cannot run on a hosted runner, such as the iOS snapshot tests (they lease a pinned
simulator), need no special handling: they run locally and CI only reads their record.

## What runs

<!-- implements: spec-cli/probata-projects/validate-brings-the-remote-ledger -->

The job runs on `ubuntu-24.04`, checks out the pull request's merge commit and:

1. Runs `tools/tests/test_prose_decisions.py` (the test behind `//tools:prose_decisions_test`). It
   reads every source file, so no suite of the ledger is re-opened by a new line elsewhere and
   `validate` alone would let it reach `main` failing.
2. Builds `//crates/alondra:alondra-spec` with bazelisk and the `ci` configuration, from the pull
   request's tree.
3. Runs `alondra-spec validate --base HEAD^1`, which runs no test and writes no file of the checkout.
   It fetches the validation ledger itself, the ref `refs/probata/ledger`, into
   `refs/probata/remotes/origin/ledger` before it lists, because a checkout brings branches only. It
   also fails on each file the pull request changes that no spec covers, the same answer as Alondra's
   delivery; the checkout brings two levels of history so it can compare with `main`.

`workflow_dispatch` runs the same job on a chosen branch. A new commit cancels the older run of
the same pull request.

## Credentials and releases
<!-- implements: ci/release-from-ci -->

The workflow grants `GITHUB_TOKEN` only `contents: read`. Checkout does not persist its credential. No repository secrets are referenced,
and there is no `pull_request_target`, deployment environment, self-hosted runner or publication
step. The action is pinned to a full commit SHA. The workflow is written as JSON, a valid YAML
mapping, so its test (`//tools:ci_test`) can inspect its structure with Python's standard parser.

First-time fork contributors still need a maintainer to inspect the changes and approve the
workflow; see [approving runs from forks](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/approve-runs-from-forks).
A fork's ledger is its own claim, so review its diff before trusting a green `CI`.

The workflow `.github/workflows/release.yml` makes the releases: its dispatch job runs in the `release`
environment, which waits for the maintainer's approval and is the only place the signing identity, the
notary key and the tap token exist, and only `deploy/brew/ci-release.py` publishes there. A pull request
that changes the release files runs its dry run with no secret at all. `deploy/brew/release.sh` makes a
whole release on the maintainer's Mac in reserve, and it and the underlying publisher refuse execution
when `GITHUB_ACTIONS=true`. See [releasing](releasing.md).

The dry run of a pull request and `.github/workflows/warm-remote-cache.yml` have three attempts each, for
the days GitHub has no `xcode-27` machine: an attempt that got none stays red even when a later one passes
([why and how](releasing.md#when-github-has-no-machine)).

## Cost

Standard GitHub-hosted runners are free for public repositories. The job needs no larger
runner, cache or artifact upload. See [GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions).
