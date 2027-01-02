# Writing and running tests

Read this before you write, change or run a test of this repository. The core rules are in
[`AGENTS.md`](../../AGENTS.md).

## Running them

- **Iterating on a failure: run the test, not the binary.** Pass the test's name or module path to
  the test binary, `bazelisk test //crates/daemon-engine:daemon_engine_test --test_arg=domain_merges::`
  (several `--test_arg` filters are allowed), instead of the whole target. Each crate has one test
  target. A run you mean to record never has a filter.
- Never rerun a failure unchanged. Read the test log and rerun only the failing target with
  `--test_arg`. No retry loops in scripts. A test that fails under load and passes alone is that
  test's bug: report it with `suggest`, do not retry until it passes.
- Never iterate with `--runs_per_test`, `--cache_test_results=no`, `--nocache_test_results` or
  `--config=release`: they skip the cache. A failure under load is reproduced inside the test (see
  "Tests"). `bazel run //tools:edit_bench` runs four passes per measurement: use `--query-only`
  unless the task is to measure. An ablation runs only the test that must fail.
- Brew packaging scripts: `python3 -m unittest discover -s deploy/brew/tests`; `bash -n` for changed
  shell scripts; `ruby -c deploy/brew/alondra.rb.in` for formula changes.

## Do not weaken the oracle

A test is the oracle that says whether the code is right. When it goes red, the code or the test is
wrong, and you find out which before you touch either:

- Never raise a tolerance, a timeout, a retry count or a target's `size` so a test passes. If the
  limit is truly wrong, say in the pull request what you measured and why the old value was wrong.
- Never re-record a snapshot just because it is red. Look at its diff first; the pull request says
  what changed in the image and why that change is the one you meant.
- Never delete, skip, tag `manual` or loosen an assertion to silence a red check or a review
  comment. Fix the code, or answer the comment with evidence.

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
- An Apple snapshot test keeps one image per component and one per full view: English, light, default
  text size. Another appearance, language or text size only when a spec scenario judges it, or when
  the state exists only in a Spanish fixture.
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
  `TEST_EXECS = "e2e"`, and listed in `tools/tests/manual_tests.txt`, so it leaves the validation
  of every edit (`docs/running-tests.md`, "Programs a test runs").
- Rust disk fixtures hold `crate::test_support::Directory` until their files, databases and tasks are
  closed; never use `std::env::temp_dir()` in tests. Swift tests that write files use
  `@Suite(.temporaryFiles)` and `TestFiles.directory()`.
- Opt-in suites (VMs, native harness, real PostgreSQL/Keycloak, load) never run as part of ordinary
  tests, hooks or releases; their commands are in `tests/native/README.md` and `docs/running-tests.md`.
- A failure that only appears under load is reproduced inside the test with fake clocks, injected
  limits and deterministic fixtures.
- A test that starts a host owns it: its folder comes from `Directory::for_unix_socket` (Rust) or
  `socketRoot()` in `agent-host/owned-host.mjs`, inside the test's TMPDIR, and
  `make reap-test-hosts` ends what an older cut left.
- Kill only a process you started and still hold the PID of; never `pkill -f` a name.
