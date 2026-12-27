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

## One suite runs every test, another the tests it leaves out
<!-- section: legacy.all-tests-overview explains: legacy.all-tests, decision:the-rest-runs-every-test, decision:every-test-runs-in-a-suite -->

The suite `all-tests` is `bazelisk test //...`: every test of the repository, and every target
built along the way. No target is named or left out by hand. A test that must not run there, because
it needs a real native CLI or a long build fixture, carries the tag `manual` in its BUILD file. The
tests tagged `manual` are kept in a list beside the test that checks it, so a new one shows up in the
pull request that tags it. The optimized builds of a test, whose names end in `_at_opt`, are tagged
`manual` only so they do not run by themselves: a wrapper test of `//...` with the same name without
the suffix already runs each one, optimized, so they are not on the list. The suite `opt-in` runs
every test on that list, so a manual test still runs before each merge. Six tests are on it: the
three native Claude tests, the two native Codex tests and the incremental build fixture. The list
belongs to the repository: Alondra's configuration does not name it. No test starts a real daemon
or orchestrator, or an agent host that talks to a real model: the hosts the tests start run with a
scripted stand-in for the native CLI, the sandbox journeys are tools started with `bazelisk run`,
and the release names no test of its own.

## The fake hosts copy the real ones
<!-- section: legacy.host-contract-overview explains: legacy.host-contract, decision:fake-hosts-pass-the-real-hosts-contract -->

Most tests talk to a fake Claude, Codex or Antigravity host written in Rust instead of the real one. A contract
pins what the real host sends: the `host_state` event at cursor 1 when a client attaches, and the
whole sequence of a turn, with a `host_state` at every change of state. The same contract runs
against the real host, started as it ships with a scripted stand-in for the native CLI, and against
its fake, both in `bazelisk test //...`. A change to the real host that the fake does not copy fails
the pull request. Claude has two fakes, the host of the orchestrator's batches and the host the
daemon's tests start for a task, and the contract checks both against the same real host. Every
fake host the orchestrator's and the daemon's tests start is one the contract checks, and the
orchestrator's batches are tested through the SQLite store, so the host and the store are tested
together.

## The pull request check
<!-- section: legacy.pull-request-check-overview explains: legacy.pull-request-check, decision:ci-builds-the-spec-validator-from-the-pull-request -->

GitHub requires one job, `CI`, before a pull request merges into main. It builds `alondra-spec` with
bazelisk and the `ci` configuration from the pull request's own tree, at the Rust version the
repository's Bazel configuration pins, and runs `alondra-spec validate`.
That command runs no test and writes nothing: it passes only when every suite and judgment the specs
list is recorded as valid for the tree. Nothing of musts is downloaded or run. The job reads the
repository and nothing else: no secret, no publication.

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
