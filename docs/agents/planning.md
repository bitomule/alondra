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
- CI has no secrets, distribution signing or publishing, and never uses `pull_request_target`.
  Keep token permissions read-only, pin actions by full commit SHA and preserve GitHub's manual
  approval for first-time fork contributors. Ad hoc signatures for test executables are allowed.
- Releases run on the maintainer's Mac. Check workflows may exist; the publisher refuses to run
  inside GitHub Actions.
- A maintainer may manually dispatch the same read-only checks to probe runners and timings.
- Tags are never moved and published bytes are never rebuilt or replaced; release a new version.
- Never export signing keys or copy signing credentials anywhere.
