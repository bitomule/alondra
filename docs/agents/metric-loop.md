# Improving a metric

Read this when the task is to make a number better: build time, test time, memory, binary size.
The core rules are in [`AGENTS.md`](../../AGENTS.md).

The loop is one change, one measurement, then keep it or revert it. Nothing else changes between two
measurements, so each number belongs to one change.

## Before the first change

1. **Freeze the bench.** Write down the exact command, the targets, the commit and the state of the
   caches it starts from. The bench does not change while the loop runs; a new bench starts a new
   loop.
2. **Measure its noise.** Run the frozen bench at least 3 times on the unchanged commit and write
   down the spread. A change smaller than that spread is noise, not a gain.
3. **Prove it sees a change.** Make one deliberate change whose effect you know (a sleep in the
   measured step, a crate that must recompile) and check the bench moves by more than its noise.
   Revert it. A bench that does not see a known change cannot judge an unknown one.

## The loop

1. Make one change.
2. Measure it with the frozen bench.
3. Keep it if it beats the noise in the right direction and breaks no test; otherwise revert it.
4. Append one line to `decision.tsv`: the commit, the change, the measurement, the noise, `kept` or
   `reverted`, and why. The file is append-only: a later line can overrule an earlier one, never
   edit it.

`decision.tsv` lives in `.scratch/` or in the task's files, never in the repository. The pull
request carries the result: the lines that were kept, with their numbers.

## The shared Bazel queue

Measuring builds and tests uses the same queue as every other checkout of the Mac:

- One measurement per pass, handed to Alondra with `run_command` (or run in the background outside
  Alondra), never a background loop of measurements.
- `bazel run //tools:edit_bench` runs four passes per measurement: use `--query-only` unless the
  task is to measure.
- Never load the Mac to make a number move: no hog processes, no saturation.
