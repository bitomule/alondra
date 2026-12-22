# Alondra agent instructions

This is the only agent instruction file of the repository: Claude Code reads `AGENTS.md` by itself
(version 2.1.277 or later) when there is no `CLAUDE.md`, so do not add one. A `CLAUDE.local.md`
would hide this file from whoever has it.

## Public repository

**Everything you commit is public and stays in git history**: code, comments, tests, fixtures,
commit messages, branch names, pull request titles, descriptions and comments, and their captures.
Never include:

- **Personal data of the maintainer or anyone else**: real emails, home paths (`/Users/<name>`),
  ids of a Mac, device or account, public IP addresses, names of their private apps or repositories
  (unless the repository is already public).
- **Secrets**: keys, tokens, passwords, certificates, `.env` files, in code, examples or history.
- **Security details not yet published**, and the infrastructure or configuration of a hosted
  service (hosts, servers, accounts, deploy steps).
- **Plans, business reports and tracker ids** of a private tracker.

Use synthetic values: `ana@example.com`, `/Users/ana`, `203.0.113.7`, `2001:db8::7`,
`00000000-0000-0000-0000-000000000001`. Private context goes on the cards Alondra sends to the user
or in the private repository that keeps it, never here.

- A captured screen shows only the invented demo world.
- Pull request titles and branch names say what changes, with no tracker ids, task ids or people:
  `Reselect disabled providers before first launch`, `fix-reselect-providers`. Link issues as `#N`.
- **Plans and internal reports go to Alondra's own files, not to the repository.** A plan, a
  research report or a review log is shared through the task that produced it, never committed.
  Scratch files go in `.scratch/` (git-ignored).
- `//tools:public_data_guard_test` fails when a tracked file carries a real email, home path, the
  maintainer's name, a public IP, a device id, a credential or a private name. Replace the value; add
  a line to `tools/public_data_allowlist.tsv` only with the reason it is harmless.
  `python3 tools/public_data_guard.py --against origin/main` checks just the lines a branch adds.
  The maintainer's name, names of private apps or repositories and hosts are never written in this
  repository, not even in the guard: they go one per line in a file outside the checkout that
  `ALONDRA_PRIVATE_LITERALS` points to. Bazel copies and watches that file (`@private_literals`), so the
  test is cached until the list or a tracked file changes, and never prints it. Without that
  variable, Bazel reads `files/private-literals.txt` in Alondra's home (`ALONDRA_HOME`, else
  `~/.alondra`), so a node's session needs no variable. Without either (a contributor's Mac) only the generic rules run, and the test passes or fails on them
  alone.
- `//crates/scenarios:transcript_guard_test` checks every transcript of the repository, whatever
  its name, and fails without that list (the same fallback applies): set `ALONDRA_PRIVATE_LITERALS=none` where there is no list
  on purpose, as the public CI does.
- Found something private already published? Tell the user with a card. Never rewrite history, close
  or delete anything on your own.

## Build and test
<!-- implements: command-runs/run-and-wake/guide-hands-waits-to-alondra -->

- Build with Bazel through the Makefile: `make build` (`bazelisk build //crates/... //apple:AlondraMac`).
  `.bazelversion` pins Bazel; Rust comes from `rules_rust`.
- Never `cargo build`, `cargo run` or `cargo check`, in a worktree or in CI: every binary has a Bazel
  target (`bazelisk build //crates/<crate>:<binary>`). A cargo `target/` in a worktree takes ~8 GB of
  the Mac's internal disk outside Bazel's bounded caches. A plan that needs a binary names its Bazel
  target.
- Tests run **only through Bazel**, never `cargo test`, `swift test` or `xcodebuild`:
  - Rust: `make test` (`bazelisk test //crates/...`).
  - Apple: `bazelisk test --build_tests_only -- //apple/... -//apple/NativeHarness/...`.
  - A new integration test needs a Bazel target, or it does not run.
- The libraries and binaries of this repository compile incrementally (`bazel/rules/rust.bzl`): an edit
  recompiles only what it changed in each crate it reaches. Declare them with that file's
  `rust_library` and `rust_binary` (or a layer macro), never rules_rust's: their compiles carry
  `no-cache`, so an incremental rlib never reaches the disk or remote cache
  (`//tools/layers:crate_layers_test` fails on one declared otherwise). The test crates that recompile
  a large library on every domain edit are declared with `incremental_rust_test`
  (`bazel/rules/rust_test.bzl`), each with a `compiles_incrementally_test`; other test crates and
  third-party crates compile from scratch and stay cached. The state lives in the output base, about
  11 GB per checkout, and goes with it. If rustc fails with an internal
  compiler error that names its incremental state, or a crate's own rlib fails to link with
  `Undefined symbols ... .llvm.<hash>`, run `make clean-incremental`. A release (`--config=release`)
  and CI compile from scratch.
- `alondra spec validate` is the done-check before committing: it must list nothing on the exact
  commit you push, as CI sees it (`## Specs` below). It also lists every changed file no spec covers, as the delivery,
  CI and a release do: passing Bazel tests do not stand in for a spec. Whoever touches a file without one
  adds it in the same pull request: a comment that names the component that answers for it
  (`implements: <component>`), or a new component with its scenarios, which the user approves. A mechanical
  change over many files has no exception: split it by component. Probata records one result per Bazel test
  target, and a change reruns only the targets whose fingerprint changed. A test that must not run there carries the tag `manual` in its BUILD
  file, never an exclusion. Iterate with `bazelisk test <target>`, then record once when the change is done. Commit
  `specs/ledger/` and any `MODULE.bazel.lock` change with the code. A conflict in `specs/ledger/` is
  resolved by taking the base's files and validating again, never by deleting the ledger.
- **Iterating on a failure: run the test, not the binary.** Pass the test's name or module path to
  the test binary, `bazelisk test //crates/daemon-engine:daemon_engine_test --test_arg=domain_merges::`
  (several `--test_arg` filters are allowed), instead of the whole target. Each crate has one test
  target. A run you mean to record never has a filter.
- `alondra spec run` runs the Bazel test targets whose fingerprint changed, and Bazel serves unchanged tests
  from its own test cache: after a `bazelisk test` of the same tree it finishes without rerunning. Never pass
  `--test_filter` or tag/size filters to a run you mean to record.
- **One Bazel queue serves every checkout of the Mac, one pass at a time**: each pass, and each
  minute it runs, holds every other checkout back. Iterate without blocking it
  (`docs/running-tests.md`, "Iterating without blocking the queue"):
  - One full validation per delivery: iterate on the targets of the crates you change, then run
    `alondra spec run` (no component) once, right before delivering. Only a later code change reopens it;
    a prose or comment edit does not.
  - Rebase only when it is needed: the delivery comes back for a conflict, or once right before that
    full validation. Never on every move of `main`. After a rebase, `bazelisk build` the crates you
    change first (it shows in seconds what new code on `main` broke), then validate once.
  - Never rerun a failure unchanged. Read the test log and rerun only the failing target with
    `--test_arg`. No retry loops in scripts. A test that fails under load and passes alone is that
    test's bug: report it with `suggest`, do not retry until it passes.
  - An Alondra node hands every Bazel command, test suite and `alondra spec run` to Alondra with
    `run_command` and ends its turn: Alondra runs it in the task's worktree and wakes the node once,
    when it ends, with its exit code and the end of its output. Never start a second copy while the
    first still waits in the queue. Outside Alondra, run it in the background with the longest limit
    the tool allows (`timeout` 7200000).
  - Never wait for it by polling: no `sleep`, `until`/`for` loops, `tail` of its output or Monitor.
    Each of those is a turn that rereads the whole conversation. End your turn: you are woken when
    the command ends, and then read only its last lines.
  - Never iterate with `--runs_per_test`, `--cache_test_results=no`, `--nocache_test_results` or
    `--config=release`: they skip the cache. A failure under load is reproduced inside the test (see
    "Tests"). `bazel run //tools:edit_bench` runs four passes per measurement: use `--query-only`
    unless the task is to measure. An ablation runs only the test that must fail.
  - Subagents never run Bazel: the task's own session builds and validates. Stacked PRs are
    revalidated only when one of them comes back.
- **Every turn rereads the whole conversation**, so the cost of a task is its number of turns times
  its context. Explore in few turns: search several patterns in one `grep`, read a match with a line
  range around it, never read again a file already read unless it changed. Send a broad search or a
  read across many files to a subagent on `sonnet`, which returns only the conclusion.
- Brew packaging scripts: `python3 -m unittest discover -s deploy/brew/tests`; `bash -n` for changed
  shell scripts; `ruby -c deploy/brew/alondra.rb.in` for formula changes.

## Repository map

- `crates/`: the Rust workspace (`alondrad` daemon, `alondra` CLI and TUI, `relay`, domain, store and
  provider crates). `agent-host/`: the Agent SDK host nodes run through.
- `apple/`: the iOS and Mac apps and their shared modules.
- `plugin/`, `plugin-orchestrator/`: the Claude Code plugins for nodes and the orchestrator.
- `tools/`: scripts, the e2e sandbox and the checks run by `//tools:*`. `deploy/`: Brew packaging and
  release. `tests/`: system and native suites.
- The website is not in this repository: never add a `web/` folder or website code here.
- Design notes in `docs/architecture/`; `docs/building-from-source.md`, `docs/running-tests.md`.

## Tests

- Every behavior change ships with a test that fails without the change and passes with it. Show it
  in the pull request: remove the fix, see the test fail, put it back, see it pass.
- Fixing a bug starts by reproducing it on a fresh `origin/main`; if it no longer happens, there is
  nothing to fix.
- Every daemon bug fix ships with a test that fails on `main` and passes with the fix, at the lowest
  layer that shows the bug. It also ships with a conversation scenario (`crates/scenarios/cases/`)
  when the bug was visible in the inbox, the task list, a task's detail or a push, or when it depends
  on the provider, GitHub, a restart or an update, or the passage of time. Extend an existing scenario
  before adding one. The pull request shows the scenario failing without the fix and passing with it
  (`bazel run //crates/scenarios:ablate`). A scenario lands only with its fix; never commit a red or
  expected-failure scenario.
- No flaky tests: no wall-clock assertions, no sleeps racing other work, no retries to hide failures.
- Every test target declares `size` or `timeout`, at least three times what it takes under load
  (`docs/running-tests.md`). `//tools:test_limits_test` fails on one that does not.
- Tests never touch the real `~/.alondra`, launchd job, Keychain, Homebrew install or provider
  logins. Use temporary `HOME` fixtures, removed on success and failure.
- A test runs no external tool (`git`, `gh`, `claude`, `codex`, a Node host, `launchctl`, any program
  but its own executable and the interpreter of its script): the test wrapper's sandbox refuses the
  exec. Today's exceptions are declared per target in `env = {"TEST_EXECS": ...}`, one entry per
  program, each with its reason in `tools/test_execs.tsv`; the list only shrinks
  (`//tools:test_execs_test` holds a ceiling). Never add an entry: run the work inside the test or
  use a double. A test that exists to run a real tool is an end-to-end test: tagged `e2e`, `manual`,
  `TEST_EXECS = "e2e"`, and named in the release's `RELEASE_ONLY_TESTS`, so it leaves the validation
  of every edit (`docs/running-tests.md`, "Programs a test runs").
- Rust disk fixtures hold `crate::test_support::Directory` until their files, databases and tasks are
  closed; never use `std::env::temp_dir()` in tests. Swift tests that write files use
  `@Suite(.temporaryFiles)` and `TestFiles.directory()`.
- Opt-in suites (VMs, native harness, real PostgreSQL/Keycloak, load) never run as part of ordinary
  tests, hooks or releases; their commands are in `tests/native/README.md` and `docs/running-tests.md`.
- Never load the shared Mac on purpose: no `yes` processes, spawners, `stress`, busy loops or
  filling the disk. A failure that only appears under load is reproduced inside the test with fake
  clocks, injected limits and deterministic fixtures.
- A test that starts a host owns it: its folder comes from `Directory::for_unix_socket` (Rust) or
  `socketRoot()` in `agent-host/owned-host.mjs`, inside the test's TMPDIR, and
  `make reap-test-hosts` ends what an older cut left.
- Kill only a process you started and still hold the PID of; never `pkill -f` a name.
- A change to what the user sees is tried in the real TUI inside tmux against a sandbox daemon
  (`make tui-sandbox SESSION=<name>`, `make tui-sandbox-stop SESSION=<name>`), and its captures go
  in the pull request.

## Specs
<!-- implements: spec-cli/run-component/guides-run-pending-once -->

- `alondra.toml` turns specs on for this repository. A component with a folder under `specs/` has
  a boundary and feature files that are its source of truth; `docs/architecture/specs.md` has the
  formats and `docs/reference/` explains them in plain words. Where prose and a spec disagree, the
  spec wins.
- A test says which scenario it verifies with a `spec: <spec>/<scenario>` comment above it. A
  behaviour change in a component with specs changes its feature files first; never edit a spec
  to make a failing test pass.
- `alondra spec validate` lists what is not validated and runs nothing. After changing a component
  with specs, its tests or its feature files: `alondra spec run` records the suites not validated,
  and a session that did not write the change judges what `validate` still lists (that each test
  checks its scenario, that a reference section is still true) and records each verdict with
  `alondra spec record`. Commit `specs/ledger/` with the change.
- An implementer passes the suites before asking for validation: `alondra spec run` without a
  component, once, on the commit it hands over (never a list of components by
  hand; a suite already validated is skipped, `--force` runs it again), with the ledger entries committed; `ready_for_validation` is refused with `suites_not_passed`
  otherwise. When a scenario clashes with a rule of this repository (a test that may not start a
  program, a layer it may not reach), or failed in two rounds, it asks for a change of specs with
  `request_spec_change` or asks the user, instead of trying another way.
- `python3 tools/public_surface.py crates/<crate>/src` prints a crate's public surface; a changed
  snapshot under `specs/` is a boundary change, not a detail.

## Release

- GitHub Actions runs the repository's checks on every pull request to `main`, the owner's and
  Alondra's included, as an additional check that stops broken code entering `main`. It does not
  replace local validation with specs and Bazel, and does not change Alondra's merge behavior.
  Whether the check is required is a branch-protection setting the maintainer decides.
- CI signs and notarizes only from `main` or a version tag, with secrets held by the `release`
  environment, which waits for the maintainer's approval on every run. A secret belongs to an
  environment, never to the repository, and only `release` and `cache-warm` exist.
  `//tools/ci:workflow_policy_test` reads every workflow and refuses a secret outside those
  environments, `pull_request_target`, `workflow_run`, an action not pinned by full commit SHA and a
  token that writes outside `release`. Keep token permissions read-only and approve every
  contributor's first run by hand. Ad hoc signatures for test executables are allowed.
- `.github/CODEOWNERS` gives the files that control CI and releases one owner, so a pull request
  that changes them waits for that owner and is never merged automatically.
- Never export signing keys or copy them anywhere but the `release` environment.
- The workflow `Release` (`.github/workflows/release.yml`, `deploy/brew/ci-release.py`) builds, signs
  and notarizes in the `release` environment and leaves a draft in the tap; the maintainer's Mac then
  runs `deploy/brew/release.sh <version> --from-draft`, which tags and publishes those bytes. The
  publisher still refuses to run inside GitHub Actions: tag, public release and formula never come
  from there. `docs/releasing.md` has the flow, the secrets and their rotation.
- `ci-release.py --dry-run` goes through every step but the upload and reports its seconds; a pull
  request that changes the release files runs it with no secret.
- A maintainer may manually dispatch the same read-only checks to probe runners and timings.
- Tags are never moved and published bytes are never rebuilt or replaced; release a new version.

## Pull requests

- One pull request per change that stands on its own; the title says what changed and why. Tests and
  localization ship in the same pull request, never as a follow-up.

## Code

- UI and code strings in English; Spanish through the existing `tr!()` and `.xcstrings`.
- Alondra is general: no maintainer-specific defaults in built-ins.
- No comments that restate the code.
- No version in the name of a new type, module, file or function. Values on the wire or on disk
  keep their bytes, held in a constant whose name carries no version.
- Control decisions never read prose. A branch that changes state or behavior decides on a type:
  an exit status, `io::ErrorKind`, an HTTP status, a documented JSON field or an Alondra error type.
  It never decides on the text of an error, a process's output or what a model wrote.
- Stored formats must decode old data: serde defaults on new fields, additive enums.
- A new screen reads the committed read index (`docs/architecture/read-side.md`); it never walks
  tasks, nodes or cards inside a view.
