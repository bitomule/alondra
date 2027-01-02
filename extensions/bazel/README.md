# Bazel runner for Probata
<!-- implements: spec-cli/migrate/installs-extensions -->

Install this folder as extensions/bazel. The versioned extension.json declares
the bazel/test capability. With no other extension installed there is nothing to declare: it
runs the tests of every rule. With another one, tag its rules or features `@bazel`.
`[runner.bazel]` in `probata.toml` holds its settings, all optional.
The adapter discovers direct test sources, filegroups and Rust test crates.
A test wrapper can opt in to discovering data files with the Bazel tag
`probata-data-tests`. The host asks the evidence operation to assess the
observed summaries before crediting checks.

## Every test of the workspace

In the complete run (`probata validate`) the extension runs every test target of the workspace, cited by a rule or not, in one `bazel test`: the ones
`bazel query 'tests(//...)'` gives, without those tagged `manual`. One that fails makes the run red. Bazel answers from its own cache for the targets whose
inputs did not change, and Probata keeps nothing for each target. `tests` chooses others with a query expression:

```toml
[runner.bazel]
tests = "//... except //e2e/..."
```

A target a rule cites always runs, whatever `tests` says. A target Bazel skips because it does not support this platform is not a failure when no rule cites it;
when one does, that rule has no proof here and the run is red. The complete run needs Bazel 7 or later (`--skip_incompatible_explicit_targets`).

With `inputs` in `[runner.bazel]` its tests are a run apart and only the targets the rules cite run.

## Discover test targets

A project with ordinary test rules needs no mapping table. Given a mark
of a rule it runs, the runner uses Bazel's own graph to find the test
targets that list the marked file in `srcs`, or name it as their
`entry_point` (`js_test`).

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
[runner.bazel]
data = ["//:extensions_test"]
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
[runner.bazel]
targets = ["//:probata_test"]
```

A list of concrete test labels is a shared suite. Every check requires
every listed target. For multiple suites, supply pairs of exact file
paths or directories ending in `/` and concrete labels. Every marked file
must match at least one row. All matching rows apply.

```toml
[runner.bazel]
targets = [
  ["tools/fmt_contract.sh", "//:fmt_contract_test"],
  ["tests/", "//:integration_test"],
]
```

Combining `data` with `targets` is an error.
Patterns and suite aliases may expand to labels with different names,
so they cannot supply the required per-target summaries.

## Execution and evidence

- `command: ["bazelisk"]` sets the program and startup arguments for both
  queries and tests. `test: ["--config=testing"]` supplies test flags only.
  Discovery runs when the tests run, never with `--list`.
- One `bazel test` runs the sorted union of all targets.
  Bazel handles caching and parallel execution.
- The extension reads the Build Event Protocol JSON report for that invocation.
  Every target required by a check needs a `PASSED` summary. Cached successes
  count. Missing, skipped and flaky results do not count as passes.
- Exit 3 with a reported test failure names the checks and the uncited targets that
  failed, and the run is red. If two checks depend on the failing target, both fail. A broken or incomplete report, a mismatched exit code or
  an infrastructure failure rejects the run.
- A target result proves that its suite passed. It cannot establish that an
  individual assertion ran or that a test correctly covers its rule. A reviewer
  still needs to check wrappers, test filters and assertions.

Run the protocol tests with `python3 -B extensions/bazel/test_bazel.py`.
They use a local fake Bazel executable and require no Bazel installation.

## Time limits

The capability declares `"limits": ["execution"]`: its `timeout` limits
how long the tests run, not how long Bazel waits for its turn. A queued Bazel
invocation writes no event to its report, so the clock starts at the report's
first event. Tests still running when the limit is over are interrupted, and
killed if Bazel does not stop within ten seconds; nothing is recorded. A Bazel
that reports its end and does not exit within five minutes, as on a busy machine,
is stopped the same way, but its report is complete and counts as if it had exited.
A queue that stops a run and starts it again later empties the report; the clock then
starts again with the next run, whose report is the one that counts.
A report without its end or without any event records nothing. The host's
`hang` setting bounds the whole call, queue included.

```toml
[runner.bazel]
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
