# Bazel runner for Probata methods
<!-- implements: spec-cli/migrate/installs-extensions -->

Install this folder as extensions/bazel. The versioned extension.json declares
the bazel/test capability. Declare `[method.unit]` with `uses = "bazel/test"` in `probata.toml`.
The adapter discovers direct test sources, filegroups and Rust test crates.
A test wrapper can opt in to discovering data files with the Bazel tag
`probata-data-tests`. The host asks the evidence operation to assess the
observed summaries before crediting checks. The remaining examples describe
the legacy direct runner interface.

## Discover test targets

A project with ordinary test rules needs no mapping table. Given a mark
for a declared method, the runner uses Bazel's own graph to find the test
targets that list the marked file in `srcs`, or name it as their
`entry_point` (`js_test`).

```toml
[method.cli]

[runner.cli]
path = "extensions/bazel/probata-bazel"
selectors = ["**/BUILD.bazel", "MODULE.bazel*"]
```

Discovery issues one `bazel query` per resolution for all `*_test` rules and
filegroups under `//...`. It follows nested filegroups across packages and
collects every source target for each linked file. A file can be a test
script for one target and a fixture for another. Ordinary `data` dependencies
never select a target.

Some wrappers execute tests supplied in `data`. Name only wrappers that
actually run those files. For example, Probata's shell harness executes
the Python tests in the `extensions` filegroup. Other targets also receive
that group as fixtures. This declaration selects the harness for those
files while ordinary shell tests still use their own `srcs`.

```toml
[runner.cli]
path = "extensions/bazel/probata-bazel"
data = ["//:extensions_test"]
selectors = ["**/BUILD.bazel", "MODULE.bazel*", "tools/extensions_test.sh"]
```

A source match takes priority over all wrappers. If no source matches,
every named wrapper containing the file in its data is required. Discovery
fails if the query fails, a wrapper is unknown or any marked file remains
unmapped. Before testing, the runner repeats resolution and rejects a
changed task. No build or test runs during resolution.

## Explicit mappings

Use `targets` to skip discovery entirely. This is useful for generated
sources, separate crate targets, or configuration-dependent `select()`
branches. A plain query sees possible branches before configuration.
For example, Probata compiles its Rust tests from its library crate.

```toml
[method.unit]

[runner.unit]
path = "extensions/bazel/probata-bazel"
targets = ["//:probata_test"]
```

A list of concrete test labels is a shared suite. Every check requires
every listed target. For multiple suites, supply pairs of exact file
paths or directories ending in `/` and concrete labels. Every marked file
must match at least one row. All matching rows apply.

```toml
[runner.cli]
path = "extensions/bazel/probata-bazel"
targets = [
  ["tools/fmt_contract.sh", "//:fmt_contract_test"],
  ["tests/", "//:integration_test"],
]
```

Choose one runner per method. Combining `data` with `targets` is an error.
Patterns and suite aliases may expand to labels with different names,
so they cannot supply the required per-target summaries.

## Execution and evidence

- `command: ["bazelisk"]` sets the program and startup arguments for both
  queries and tests. `test: ["--config=testing"]` supplies test flags only.
  Declare BUILD files and other files that choose which tests run in
  `selectors`. Changes to these files reopen the checks of the method. Use
  `inputs` for helpers and fixtures that only affect execution. Discovery
  runs during verification. The host uses fingerprints
  to decide whether verification is necessary before it queries Bazel.
- Each test target has a fingerprint: its rule, its sources and the fingerprints
  of everything it depends on, from one `bazel query deps(...)`, plus the test
  flags, `MODULE.bazel`, its lock file, `.bazelrc` and `.bazelversion`. A pass
  is recorded per target in `.probata/runs/bazel-targets.json`. A later run
  executes only the targets whose fingerprint changed, so after a rebase that
  changes one package only its targets and their dependents repeat. A target
  that several checks or methods share runs once. Failed, flaky or refused
  runs record nothing. The evidence lists every fingerprint and the reused targets.
- One `bazel test` runs the sorted union of all targets needed by the batch.
  Bazel handles caching and parallel execution.
- The extension reads the Build Event Protocol JSON report for that invocation.
  Every target required by a check needs a `PASSED` summary. Cached successes
  count. Missing, skipped and flaky results do not count as passes.
- Exit 3 with a reported test failure allows unrelated checks to pass if all
  their targets passed. If two checks depend on the failing target, neither
  receives a pass. A broken or incomplete report, a mismatched exit code or
  an infrastructure failure rejects the run.
- A target result proves that its suite passed. It cannot establish that an
  individual assertion ran or that a test correctly covers its rule. A reviewer
  still needs to check wrappers, test filters and assertions.

Run the protocol tests with `python3 -B extensions/bazel/test_bazel.py`.
They use a local fake Bazel executable and require no Bazel installation.

## Time limits

The capability declares `"limits": ["execution"]`: a method's `timeout` limits
how long the tests run, not how long Bazel waits for its turn. A queued Bazel
invocation writes no event to its report, so the clock starts at the report's
first event. Tests still running when the limit is over are interrupted, and
killed if Bazel does not stop within ten seconds; nothing is recorded. A Bazel
that reports its end and does not exit within a minute is stopped the same way,
and a report without its end or without any event records nothing. The host's
`hang` setting bounds the whole call, queue included.

```toml
[method.unit]
uses = "bazel/test"

[runner.unit]
path = "extensions/bazel/probata-bazel"
timeout = "20min"
hang = "6h"
```

## Shared targets

Within one `probata validate`, a target that two tasks share runs once when both
use the same command and flags: the later task reuses its summary. The next
verification runs it again.

## What does not count

A marked test that a filter leaves out, or that Bazel skips, has no passing
summary and its check is not credited; the result says which. A test Bazel
serves from its cache passes, since the cache key covers its inputs. A Bazel
exit other than 0 (all passed) or 3 (some tests failed) is a failure of the
build or of Bazel and records nothing.
