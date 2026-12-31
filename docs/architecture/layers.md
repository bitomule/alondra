# Crate layers
<!-- implements: ci/build-files -->

Every production Rust crate has one layer, and a dependency may only point at the layers its own is
allowed to use. The goal is the build: a crate that only the roots link is a leaf, so editing it
recompiles that crate, its test and the link of the root, not half the repository
([build-graph.md](build-graph.md)).

## The layers

| Layer | May depend on | Who sees it |
|---|---|---|
| `foundation` | foundation | everyone |
| `domain` | foundation, domain | every layer but foundation |
| `domain-rules` | foundation, domain | roots |
| `ports` | foundation, domain, ports | ports, application, adapters, roots |
| `application` | foundation, domain, ports | roots |
| `adapter-in` | foundation, domain, ports | roots |
| `adapter-out` | foundation, domain, ports | roots |
| `adapter-private` | foundation, domain, ports | only the adapters that own it |
| `root` | foundation, domain, domain-rules, ports, application, adapters | nobody |

Pieces of the application never depend on each other, and adapters never depend on each other or on
the application: they talk through ports, and the roots wire them together.

## The crates

[`tools/layers/crate_layers.bzl`](../../tools/layers/crate_layers.bzl) is the table.

| Layer | Packages |
|---|---|
| foundation | `foundation` (with the clock, the daemon's log, its locks and atomic saves), `process-group`, `host` (Bonjour, the Claude Code install and its updater, the record of failed starts, the Homebrew install and the user the process runs as: what the CLI, the server and the clients reach by themselves), `e2e`, `scenarios-transcript`, `spec-engine` (specs, boundaries, decisions and what is validated, read from the files its caller hands it), `spec-cli` (the `alondra spec` commands, which `alondra-spec` runs alone), `language` (the languages Alondra speaks), `spec-help` (what Probata says of the specs of a project while someone changes them, in the user's language, for the terminal and the apps) |
| domain | `domain`, `domain-model` (the domain's state, its reads and the guards the screens share), `core` (mixed: its config, options and home lock still read and write Alondra's home) |
| domain-rules | `domain-rules` (what each command changes, behind the model's `DomainRules` port: the root hands it to the store when it opens it) |
| ports | `engine-ports`, `provider-contract`, `view-model`, `client-port`, `store`, `agent-application`, `daemon-engine-model` (the launch data, options and replies the engine and its adapters share), `daemon-support` (the domain's authority, its content files, the hook texts and the schedules the engine and its adapters share), `engine-kernel-api` (what the engine's pieces use of the kernel, written on `dyn Runtime`: the journal's records, the SDK backend, handovers, launches, accounts, start failures, the capture of metrics, sessions, the settings projection, the observers of commits and their seals) |
| application | `engine-kernel` (the `Runtime` itself: only the roots open it, and only they and the tests depend on it), `daemon-engine`, `engine-admission`, `engine-orchestrator`, `engine-sdk`, `engine-github`, `engine-live`, `engine-mcp`, `engine-worktrees`, `views` |
| adapter-in | `daemon-server` (the daemon's routes, transports, pushes and screens' cache), `cli`, `cli-tui`, `cli-mcp`, `cli-report`, `client-transport`, `spec-help-apple` (the spec help behind C functions, the only Rust of this repository the iPhone and Mac apps link) |
| adapter-out | `github-gh`, `provider-antigravity`, `provider-claude`, `provider-codex`, `store-sqlite`, `agent-runtime`, `system` (git, the task worktrees, the disks, the provider accounts, the processes, Alondra's plugins, the MCP sign-in listeners and the wall clock, behind the `Worktrees`, `Disk`, `Accounts`, `Processes`, `Plugins`, `SignInReturns` and `ScheduleClock` ports) |
| adapter-private | `agent-protocol` (the wire contract with a provider's host) and `provider-host` (the durable transport to that host), both shared by `provider-antigravity`, `provider-claude` and `provider-codex` |
| root | `alondrad`, `alondra`, `relay`, `scenarios`, `tools/sandbox` |

`machine-model`, `provider-conformance`, `engine-doubles` and other `testonly` targets are tests:
they have no layer and the rule does not apply to them, with one exception. No `testonly` library
builds a production crate a second time, as the `test-hooks` builds did: every crate between it and
its tests would compile twice. A test registers the doubles it needs in the runtime it opens, and
what only tests change is set at run time.

A test has the layer of its package too. A test outside the root may not depend on a crate or a
binary of the root, through `deps` or `data` at any depth: it would rerun on every edit of every
crate the daemon links, whatever it checks. It tests against a port or its double, or it lives in
the root. `ROOT_TEST_CONSUMERS` in the table lists the packages whose tests run the binaries (the
system and sandbox suites), and only shrinks. The tests of the real `alondrad` and `alondra` are
`//crates/alondrad:binary_smoke_test`.

## Declaring a crate

A production crate is declared only with the macro of its layer, from
[`tools/layers/crates.bzl`](../../tools/layers/crates.bzl): `foundation_crate`, `domain_crate`,
`port_crate`, `application_crate`, `adapter_in_crate`, `adapter_in_static_library` (what Swift
links), `adapter_out_crate`,
`adapter_private_crate`, `root_library` and `root_binary`. They take the same fixed parameters
(`name`, `srcs`, `deps`, `crate_name`, `crate_root`, `compile_data`, `version`, and
`test_visibility` for the packages whose tests use the crate). Each one:

- fails at loading when the package's layer in the table is another one;
- sets the crate's visibility to the `package_group` of each layer allowed to use it
  (`//tools/layers:<layer>`), the dependents in the exception list and `test_visibility`;
- adds `<name>_layer_test`, whose analysis fails when the crate, or any crate below it, breaks the
  rule.

A new crate adds its package to the table and uses the macro. Unit tests and `testonly` libraries
are declared as before.

## What enforces it

- **Visibility.** A crate is visible only to the layers allowed to use it, so a forbidden dependency
  is a "target is not visible" error in any build.
- **`LayerInfo` and an aspect.** `<name>_layer_test` applies `layer_aspect` along `deps`: it gives
  every crate its `LayerInfo` and fails the analysis with the crate, both layers and the rule broken.
  It also covers a dependency that `test_visibility` lets through.
- **`//tools/layers:crate_layers_test`.** A `genquery` reads every Rust target under `//:tree`. The
  test fails on a production `rust_library` or `rust_binary` whose `generator_function` is not a
  role macro, on a package with crates but no layer (or the reverse), on a forbidden dependency in
  any branch of a `select`, on a `testonly` library that builds a production crate again, on an
  unused exception, and on a test outside the root that reaches a crate or binary of the root (a
  second `genquery` gives every rule with what it reads, and the test follows them). It runs in
  `bazelisk test //...`, the suite of the `legacy` component.

Why this combination, for Bazel 8.4:

- Legacy macros, not symbolic ones: a symbolic macro cannot call `glob()`, its targets'
  visibility is relative to the `.bzl` package, and its targets may not report the macro as
  `generator_function` ([macros](https://bazel.build/versions/8.4.2/extending/macros),
  [bazel#25705](https://github.com/bazelbuild/bazel/issues/25705)). A legacy macro is transparent
  to visibility and sets `generator_function`
  ([legacy macros](https://bazel.build/extending/legacy-macros)).
- Visibility is checked in every build at no cost, but its message only says "not visible"
  ([visibility](https://bazel.build/concepts/visibility)); the aspect names the rule broken.
- Nothing stops a BUILD file from loading `rust_library` from rules_rust: `visibility()` only
  restricts loading of this repository's own `.bzl` files. The census closes that gap.

## Exceptions

The rule has no exceptions any more. `LAYER_EXCEPTIONS` in the table listed the dependencies that
broke it, by dependent package: 62 when it was introduced, and none since phase 8 of the plan to
empty it. `EXCEPTION_CEILING` in `tools/layers/crate_layers_test.py` is 0, and the test fails on any
entry: adding one means raising that ceiling in the same change, in plain sight of review. The
paragraphs below say how each entry went.

The phases of the build-graph plan empty it: `engine-ports` (phase 3) and the wide application
(phase 4) remove the application's dependencies on its sisters, and the five of `daemon-server` on
the engine, which phase 6 added when it took the server out of the root (a decision of the user's
while the engine is not yet behind ports). Its sixth, on `github-gh`, is gone: the server takes
GitHub from the registry of ports, and only `alondrad_production`, the library of the `alondrad`
binary, links the real client. Its entry on `daemon-support` is gone too (phase 7e): the modules only the server
used (device sign-in in `auth`, pushes, updates, relaunch, the scoped reads, …) live in the server;
the ones it shares with the engine went lower, `blocking_work` and `uuid` to `foundation` and the
file and network helpers (`approval_lease`, `uploads`, `service_files`, `watcher`, the cutover
marker, …) to `engine-ports`, which `daemon-support` re-exports for the engine.
Phase 7c took three more away: the server reaches `engine-sdk`, `engine-admission` and
`engine-orchestrator` only through the port `DomainApi` of `engine-ports`, whose parts each of
those pieces gives the registry in its `wire`, and the root, not the server, opens the daemon and
runs `--preflight`. Phase 7d took the last one, on `daemon-engine`: the server reads the live view
(its nodes, what each node's host reported, the contexts and the waits), the
accounts, the messages to nodes, the orchestrator's tools, the pull requests and the MCP servers
through the parts of `DomainApi` that `daemon-engine` gives the registry, and the values they speak
in (`live_view`, `mcp`, `pr_images`, `options`, `issues`, `local_actions`, …) live in
`engine-ports`. `daemon-server` has no exception left, and links the engine only in its tests.
Phase 3b moved `agent-runtime`
behind the `AgentHost` port of `engine-ports`: no provider or piece of the engine depends on it,
only the roots and the tests that start real hosts.

Phase 5f put the providers behind the `AgentProvider` port of `engine-ports`: `engine-sdk` asks the
registry for the provider a task's binding names and runs its `AgentWorker`, so it depends on none
of `provider-claude`, `provider-codex` and `provider-antigravity` (three entries gone, the ceiling
down from 52 to 49). The adapter of the SDK's hosts is `agent-runtime`, behind `AgentHost`: no
`sdk-host` crate was needed. Nothing else of the engine names the Antigravity crates: the live view
asks the registry's adapter for agy's messages (`AgentProvider::native_message`), so `engine-live` and
`daemon-engine` read plain JSON. The Claude and Codex providers are still reached directly by
`daemon-engine`, `engine-live`, `engine-mcp` and `store-sqlite`.

Phase 2 of the plan to empty the list put the data the engine shares with its adapters in the
`ports` layer, the criterion phase 7e used for `uploads`, `stored_files` and `watcher`:
`daemon-support` and `daemon-engine-model` are ports now, and the 21 entries of the crates that
depended on them went with it (the ceiling down from 46 to 25). Before the move each lost what tied
it to a layer above: the elicitation helpers the hook texts and both providers use live in `core`
(`model::elicitation`), so `daemon-support` no longer depends on `provider-claude`, and Codex lost
its copy; the wall-clock timers of the schedule runner are the `system` adapter's, behind the
`ScheduleClock` port of `engine-ports` the runner asks the registry for; the HTTP side of a reply
(its response and the status of each domain refusal) is `daemon-server`'s, and the model keeps only
the `Reply` value; and the model takes `locks` and `save` from `foundation`. They are not part of
`engine-ports` because an edit there reopens far more of the build than an edit of either of them.

The three providers share one transport to their hosts, `provider-host`: launch, adoption, ownership,
commands, receipts, the host's journal and the orchestrator's batches. Each provider declares what
its host is and can do (`HostSpec`: its SDK release, the capabilities it must announce, whether it
watches a native child, runs an orchestrator, continues a CLI session or reads MCP servers) and
translates its native session (`NativeProvider`: its normalizer and its answers to decisions). The
per-provider copies of the protocol (`codex-protocol`, `antigravity-protocol`) went with it: each
provider's SDK release is a value of `agent-protocol`. `PRIVATE_TO` names the adapters an
`adapter-private` crate belongs to, so one crate can be private to several.

Phase 5 put the orchestrator's batches behind the `BatchProvider` port of `engine-ports`
(`batch_hosts.rs`), with neutral types for the profile, the MCP server and what the host saw, and
the batch's claim (`BatchOwner`) as the host's owner: Claude and Codex each add theirs in their
`wire`, and `engine-orchestrator` depends on neither (two entries gone, the ceiling down from 24 to
22). Its two drivers stay apart.

Phase 6 took `daemon-engine` and `engine-sdk` off GitHub, the worktrees and the MCP servers (five
entries, the ceiling down from 22 to 17). `engine-github`, `engine-worktrees` and `engine-mcp` each
give the registry their own port in their `wire`, which `alondrad` calls: the pull requests and the
MCP servers are the parts `PullRequestsApi` and `McpApi` of `DomainApi`, which `daemon-engine` gave
until then, and the worktrees each task's nodes work in are the port `TaskWorktrees`, which
`SdkEngine` forwarded until then. A system command is the kernel's
`RuntimeRecords::execute_system_command`, not a wrapper of `engine-github`. `daemon-engine` no
longer re-exports those three crates; the root and the tests name them. What a provider's agent
configures of its MCP servers (whose each one is, how it is deleted and whether its settings still
hold it) is the port `McpServers`, which `provider-claude` gives the registry, so `engine-mcp` no
longer depends on Claude.

Phase 4 of the plan took five more away (the ceiling down from 17 to 12): `daemon-engine` reads what
a Claude or Codex host said through `AgentProvider` (`sdk_message`, `native_message`,
`context_event`, `live_scope`) and hands `engine-live` the message itself, the values they carry
(`ContextEvent`, `Cached`, `LiveScope`) are in `provider-contract`, each provider adds its
`SessionWorktrees` to `worktrees::EveryProvider` in its `wire`, and `store-sqlite` takes the Codex
message whose token counters it measures from the observation's `ObservationNormalizer`
(`codex_message`). No crate but the roots and the tests reaches the Claude or Codex provider directly any longer.

Phase 7 split the kernel into its port and its implementation. What the engine's pieces used of
`engine-kernel` and is written on `dyn Runtime` (`RuntimeRecords`, the SDK backend and `SdkOf`,
launches, the accounts file, start failures, untaken work,
the capture of metrics, `CommitObserver`, sessions, the settings projection, the seals, the
journal's names and the packet a new stage starts from) moved to `engine-kernel-api`, a crate of the `ports` layer; the kernel re-exports
it and keeps a thin `enable_sdk`. What `engine-github`, `engine-mcp` and `engine-orchestrator` still
asked of the kernel's own type is on `Runtime` now (`publish_batch_report`, the orchestrator's
capabilities and counters, plan mode, the batches' outcomes, the metrics' inputs, the bearer's
commit with a check, the lanes of blocking work and the stored reads), and the double `Forwarded`
hands them on. `daemon-engine` no longer opens a runtime in production: how its tests and the
crates above open one is `src/opening.rs`, and the transport's fixtures are
`src/domain_transport/fixtures.rs`, files each test crate compiles as modules of its own, and
`alondrad` compiles the first one too. The seven entries on `engine-kernel` went with it (the
ceiling down from 8 to 1): only the roots and the tests see the kernel.
Measured with `edit_bench --query-only` (crates / test targets reopened) on main at b6741b9: an edit of
`domain_runtime.rs` in the kernel went from 18 / 88 to 10 / 71. An edit of the port (its `domain_runtime.rs`
or `sdk_backend.rs`) still reopens 18 / 88, what any edit of the kernel reopened before the split.

Phase 8 took the last one, `daemon-engine` → `engine-live`. What each node's host observes
(`Report`, `Envelope`, `Reported` with the SDK's, Codex's and Antigravity's
readings, and `NodeWork`) are values of `engine-ports` (`node_reports`, `node_work`); the node
reports themselves (`Reports`) are an extension `engine-live` keeps on the runtime, as it keeps the
contexts. `daemon-engine` asks for both through the port `LiveReports`, which `engine-live` gives
the registry in its `wire` and `alondrad` calls: a node's reports, what its host
said and that it ended, the threads it runs, its wait file and what each task measured of its
conversation. The list is empty (the ceiling down from 1 to 0): no crate breaks the rule.
