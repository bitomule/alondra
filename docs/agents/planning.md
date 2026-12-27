# Planning a change

Read this before you plan a change to this repository. The core rules are in
[`AGENTS.md`](../../AGENTS.md).

## Specs

- `alondra.toml` turns specs on for this repository. A component with a folder under `specs/` has
  a boundary and feature files that are its source of truth; `docs/architecture/specs.md` has the
  formats and `docs/reference/` explains them in plain words. Where prose and a spec disagree, the
  spec wins.
- A test says which scenario it verifies with a `spec: <spec>/<scenario>` comment above it. A
  behaviour change in a component with specs changes its feature files first; never edit a spec
  to make a failing test pass.
- How the work is validated before delivery is in [`closing.md`](closing.md).

## Pull requests

- One pull request per change that stands on its own; the title says what changed and why. Tests and
  localization ship in the same pull request, never as a follow-up.
- A plan that needs a binary names its Bazel target.

## Release

- GitHub Actions runs the repository's checks on every pull request to `main`, the owner's and
  Alondra's included, as an additional check that stops broken code entering `main`. It does not
  replace local validation with specs and Bazel, and does not change Alondra's merge behavior.
  Whether the check is required is a branch-protection setting the maintainer decides.
- CI signs and notarizes only from `main` or a version tag, with secrets held by the `release`
  environment, which waits for the maintainer's approval on every run. A secret belongs to an
  environment, never to the repository, and only `release`, `cache-warm` and `pull-request` exist. The
  last one is the only one a pull request reaches and holds one key, which reads the remote cache.
  `//tools/ci:workflow_policy_test` reads every workflow and refuses a secret outside those
  environments, `pull_request_target`, `workflow_run`, an action not pinned by full commit SHA and a
  token that writes outside `release`. Keep token permissions read-only and approve every
  contributor's first run by hand. Ad hoc signatures for test executables are allowed.
- `.github/CODEOWNERS` gives the files that control CI and releases one owner, so a pull request
  that changes them waits for that owner and is never merged automatically.
- Never export signing keys or copy them anywhere but the `release` environment.
- The workflow `Release` (`.github/workflows/release.yml`, `deploy/brew/ci-release.py`) makes the whole
  release in the `release` environment: it builds, signs, notarizes, tests and rehearses, and only then
  uploads, tags, publishes and writes the formula. A run that was cut goes on with **Re-run jobs**, on the
  bytes it had uploaded. `deploy/brew/release.sh <version>` makes a whole release on the maintainer's
  Mac, only in reserve, and refuses to run inside GitHub Actions. `docs/releasing.md` has the flow, the
  secrets and their rotation.
- A release made on the Mac also publishes the TestFlight beta of the apps when they changed. Before it, run
  `make beta-status` and, when a beta is due, write its notes for `--beta-notes`. **Exit 3 means the release is
  published and the beta is not**: tell the maintainer with a card that has the reason `release.sh` printed,
  never only in your last message.
- `ci-release.py --dry-run` goes through every step but the upload, the tag and the publication and
  reports its seconds; a pull request that changes the release files runs it with no secret.
- A maintainer may manually dispatch the same read-only checks to probe runners and timings.
- Tags are never moved and published bytes are never rebuilt or replaced; release a new version.
