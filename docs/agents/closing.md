# Closing a change

Read this before you validate, deliver or report on a change to this repository. The core rules are
in [`AGENTS.md`](../../AGENTS.md).

## Validation

Who you are says how you validate:

| | What is left | Run the pending tests | Record a judgment |
|---|---|---|---|
| An agent Alondra runs | `spec_validate` | `spec_run` | `record_validation` |
| A person, or an agent outside Alondra | `alondra spec validate` | `alondra spec run` | `probata judge` |

An agent Alondra runs uses its tools and never the installed `alondra` or `alondra-spec`, which its
host refuses. Below, "the list" is what the first column gives and "the run" the second.

- The list is the done-check of a delivery: it must be empty on the exact
  commit you push, as CI sees it ("Specs" below). It also lists every changed file no spec covers, as the delivery,
  CI and a release do: passing Bazel tests do not stand in for a spec. Whoever touches a file without one
  adds it in the same pull request: a comment that names the component that answers for it
  (`implements: <component>`), or a new component with its scenarios, which the user approves. A mechanical
  change over many files has no exception: split it by component. Probata records one result per Bazel test
  target, and a change reruns only the targets whose fingerprint changed. A test that must not run there carries the tag `manual` in its BUILD
  file, never an exclusion. Iterate with `bazelisk test <target>`, then record once when the change is done. Commit
  any `MODULE.bazel.lock` change with the code.
- The results are not files of a branch: Probata keeps them in the git ref `refs/probata/ledger`, which
  the run and each recorded judgment write and share with `origin`. There is nothing of them to
  commit and no conflict to resolve. When they did not reach `origin`, do the run again.
- The run covers the Bazel test targets whose fingerprint changed, and Bazel serves unchanged tests
  from its own test cache: after a `bazelisk test` of the same tree it finishes without rerunning. Never pass
  `--test_filter` or tag/size filters to a run you mean to record.
- One full validation per delivery: iterate on the targets of the crates you change, then do
  the run (no component) once, right before delivering. Only a later code change reopens it;
  a prose or comment edit does not.
- The run does not compile the apps nor measure the views. Before delivering a change to code, also
  run `make mac-checks` once (with `run_command` for an agent Alondra runs), and again only if the code
  changes after it; a change of documentation only does not need it.
- Rebase only when it is needed: the delivery comes back for a conflict, or once right before that
  full validation. Never on every move of `main`. After a rebase, `bazelisk build` the crates you
  change first (it shows in seconds what new code on `main` broke), then validate once.
- Stacked PRs are revalidated only when one of them comes back.

## Specs
<!-- implements: spec-cli/run-component/guides-run-pending-once -->

- The list runs nothing. After changing a component with specs, its tests or its feature files, the
  run records the suites not validated, and a session that did not write the change judges what is
  still listed (the rules an agent judges, and whether the scenarios of a feature cover its promise)
  and records each verdict.
- An implementer passes the suites before asking for validation: the run without a
  component, once, on the commit it hands over (never a list of components by
  hand; a suite already validated is skipped); `ready_for_validation` is refused with
  `suites_not_passed` otherwise. When a scenario clashes with a rule of this repository (a test that may not start a
  program, a layer it may not reach), or failed in two rounds, it asks for a change of specs with
  `request_spec_change` or asks the user, instead of trying another way.

## Evidence in the pull request

- Every behavior change shows its ablation: remove the fix, see the test fail, put it back, see it
  pass ([`testing.md`](testing.md)).
- A change to what the user sees is tried in the real TUI inside tmux against a sandbox daemon
  (`make tui-sandbox SESSION=<name>`, `make tui-sandbox-stop SESSION=<name>`), and its captures go
  in the pull request.

## Levels of certainty

Every claim in a report, a pull request or a delivery card carries the level of what backs it, so a
reader sees at a glance what was really run:

1. **Said**: stated, nothing checked.
2. **Cited**: points at the code, `path:line` or a symbol.
3. **Reasoned**: follows from cited code, nothing run.
4. **Run**: a test or command ran green, and red without the change (an ablation).
5. **Reproduced**: seen working in the real app or TUI, with its capture.

Write the level next to the claim, and the evidence that earns it:

```text
- The retry no longer loops (4: `bazelisk test //crates/x:x_test --test_arg=retry::` red without
  the fix, green with it).
- The Mac app shows the new state (5: capture in the description).
- Old stored tasks still decode (2: `#[serde(default)]` on the new field, `path/to/task.rs:61`).
```

A check on a surface that cannot see the change does not earn level 4 or 5: write "not verified on
<surface>: <why>" instead.
