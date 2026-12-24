# Running suites

## A component's run skips what is validated
<!-- section: spec-cli.run-component-overview explains: spec-cli.run-component -->

`alondra spec run <component>` runs only the suites of that component whose ledger entry is missing
or stale. A suite already recorded at its current fingerprint does not run: the command prints
`<component>/<suite>: already validated` and moves on, and a component with nothing left ends with
0 without running anything. `--suite <id>` works the same for one suite. `--force` runs every named
suite again and records the ones that pass.

A node runs `alondra spec run` without a component once, on the commit it hands over, through
run_command. That one run covers every suite not validated, the suite of the component that owns
the rest of the repository included, last. Naming that component or a list of components by hand
only repeats work the run already does: each repeat is another pass through the machine's single
Bazel queue.

A suite that fails or is stopped by its time limit is not recorded, so the next run of the same
component runs it again while the suites that passed stay skipped.
