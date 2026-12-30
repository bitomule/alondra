# Alondra agent instructions

This is the only agent instruction file that loads by itself: Claude Code reads `AGENTS.md` by itself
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

## When to read what

This file holds the rules every turn needs. The rest load when the work reaches them: read the file
before that step, once per task.

- Before you plan a change: [`docs/agents/planning.md`](docs/agents/planning.md) (specs, pull
  requests, release).
- Before you write, change or run a test: [`docs/agents/testing.md`](docs/agents/testing.md).
- Before you write, change or refactor code: [`docs/agents/code.md`](docs/agents/code.md).
- Before you validate, deliver or report: [`docs/agents/closing.md`](docs/agents/closing.md)
  (validation, the ledger, captures, levels of certainty).
- When the task is to improve a metric: [`docs/agents/metric-loop.md`](docs/agents/metric-loop.md).

## Build and test
<!-- implements: command-runs/run-and-wake/guide-hands-waits-to-alondra -->
<!-- implements: spec-cli/run-component/guides-run-pending-once -->

- Build with Bazel through the Makefile: `make build` (`bazelisk build //crates/... //apple:AlondraMac`).
  `.bazelversion` pins Bazel; Rust comes from `rules_rust`.
- Never `cargo build`, `cargo run` or `cargo check`, in a worktree or in CI: every binary has a Bazel
  target (`bazelisk build //crates/<crate>:<binary>`). A cargo `target/` in a worktree takes ~8 GB of
  the Mac's internal disk outside Bazel's bounded caches.
- Tests run **only through Bazel**, never `cargo test`, `swift test` or `xcodebuild`:
  - Rust: `make test` (`bazelisk test //crates/...`).
  - Apple: `bazelisk test --build_tests_only -- //apple/... -//apple/NativeHarness/...`.
  - A new integration test needs a Bazel target, or it does not run.
- Never weaken the oracle: no raised tolerance or timeout to make a test pass, no snapshot
  re-recorded without explaining its diff ([`docs/agents/testing.md`](docs/agents/testing.md)).
- **One Bazel queue serves every checkout of the Mac, one pass at a time**: each pass, and each
  minute it runs, holds every other checkout back. Iterate without blocking it
  (`docs/running-tests.md`, "Iterating without blocking the queue"):
  - An agent Alondra runs hands every Bazel command and test suite to Alondra with `run_command`,
    and the pending tests of the specs with `spec_run`, and ends its turn: Alondra runs it in the task's worktree and wakes the node once,
    when it ends, with its exit code and the end of its output. Never start a second copy while the
    first still waits in the queue. Outside Alondra, run it in the background with the longest limit
    the tool allows (`timeout` 7200000).
  - Never wait for it by polling: no `sleep`, `until`/`for` loops, `tail` of its output or Monitor.
    Each of those is a turn that rereads the whole conversation. End your turn: you are woken when
    the command ends, and then read only its last lines.
  - Before handing work over, run the pending tests of the specs once, without a component, on the
    commit you hand over, never a list of components by hand: an agent Alondra runs calls `spec_run`;
    a person, or an agent outside Alondra, runs `alondra spec run`
    ([`docs/agents/closing.md`](docs/agents/closing.md)).
  - Before handing over a change to code, also run `make mac-checks` once (with `run_command` for an
    agent Alondra runs): both apps compile and every view fits its CPU budget. Run it again only if
    the code changes after it; a change of documentation only does not need it. No spec, delivery or
    release asks for it, so nothing else notices when it is skipped.
  - An agent Alondra runs never runs the installed `alondra` or `alondra-spec`: its host refuses them.
    It uses its tools, and tries a change of the program with the one built in the worktree
    (`bazel-bin/…`) or the sandbox's (`$SANDBOX_DIR/bin/alondra`).
  - Subagents never run Bazel: the task's own session builds and validates.
- Never load the shared Mac on purpose: no `yes` processes, spawners, `stress`, busy loops or
  filling the disk.
- **Every turn rereads the whole conversation**, so the cost of a task is its number of turns times
  its context. Explore in few turns: search several patterns in one `grep`, read a match with a line
  range around it, never read again a file already read unless it changed. Send a broad search or a
  read across many files to a subagent on `sonnet`, which returns only the conclusion.

## Repository map

- `crates/`: the Rust workspace (`alondrad` daemon, `alondra` CLI and TUI, `relay`, domain, store and
  provider crates). `agent-host/`: the Agent SDK host nodes run through.
- `apple/`: the iOS and Mac apps and their shared modules.
- `plugin/`, `plugin-orchestrator/`: the Claude Code plugins for nodes and the orchestrator.
- `tools/`: scripts, the e2e sandbox and the checks run by `//tools:*`. `deploy/`: Brew packaging and
  release. `tests/`: system and native suites.
- The website is not in this repository: never add a `web/` folder or website code here.
- Design notes in `docs/architecture/`; `docs/building-from-source.md`, `docs/running-tests.md`.
