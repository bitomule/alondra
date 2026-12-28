# Worktree volume measurements

How fast a task's worktree is depends on where it lives. These numbers compare the system disk,
where worktrees live today (`<repo>/.claude/worktrees`), with a volume of their own, on the same Mac
and at the same commit.

## How to measure

```sh
make worktree-volume-bench ROOT=<folder> COMMIT=<sha> BENCH_JSON=<file>
```

`tools/worktree_volume_bench.py` makes throwaway worktrees in `ROOT`, with no branch, at `COMMIT`,
and measures in them:

- **`git worktree add`**: five worktrees made one after another; median, min and max.
- **Clean build**: `bazelisk build //crates/... //apple:AlondraMac` in a new worktree. A new path gets
  a new Bazel output base, with the usual disk and remote caches: what a new task pays.
- **Incremental build**: the same build after a change to `crates/daemon-support/src/lib.rs` that no
  cache has seen, so every run compiles it and what depends on it.
- **Tests**: `bazelisk test //...`, with `--nocache_test_results`. Rows measured before the
  repository moved its validation to specs ran the test targets its old check list named instead.
- **fseventsd and Spotlight**: once a second during each run, the CPU and resident memory of
  `fseventsd` and of Spotlight (`mds`, `mds_stores`, `mdworker*`), summed per group, as mean and peak.
  CPU is a share of one core, so a peak above 100 % uses more than one.
- **Disk**: transfers per second and MB/s of each disk, from `iostat`. macOS has no I/O wait figure
  (`top` and `iostat` report none), so the disk shows up as how busy it is.

Times are Bazel's own (`Elapsed time`), not the wait in the shared build queue. Sampling starts when
Bazel starts working. The script needs no sudo and removes only what it made, also when it fails or
is stopped: its worktrees and their Bazel output base.

## Reading the numbers

- The Mac is shared with other builds, and the clean build mostly fetches from the caches, so it
  varies from run to run: two runs at the same commit on the system disk took 128.6 s and 40.8 s.
  Compare the incremental build and the tests first, and the clean build only by a wide margin.
- `disk0` is the internal SSD, which holds the worktree on the system disk and the new volume alike.
  `disk4` is an external SSD that holds Bazel's output base on the measured Mac, so most build
  outputs are written there wherever the worktree is.

## Baseline: system disk

Apple M3 Pro, 18 GB, macOS 26.6.2. Folder `<repo>/.claude/worktrees` on the system disk, commit
`e7680bc54ad2`, 13 November 2026.

`git worktree add`: median 4.04 s (min 3.11, max 7.89, 5 runs).

| Run | Bazel time | fseventsd CPU (mean / peak) | fseventsd memory | Spotlight CPU | Spotlight memory |
|---|---|---|---|---|---|
| Clean build | 40.8 s | 8.2 % / 33.6 % | 7.8 MB / 10.8 MB | 14.2 % / 39.9 % | 86.9 MB / 130.2 MB |
| Incremental build | 288.7 s | 1.3 % / 26.4 % | 5.4 MB / 13.4 MB | 14.5 % / 375.4 % | 112.2 MB / 544.0 MB |
| Tests | 502.5 s | 2.9 % / 37.4 % | 7.6 MB / 11.2 MB | 18.2 % / 413.5 % | 317.4 MB / 674.4 MB |

| Run | Disk | Transfers/s (mean / peak) | MB/s (mean / peak) |
|---|---|---|---|
| Clean build | disk0 (internal) | 8640.6 / 21201.0 | 174.6 / 821.5 |
| Clean build | disk4 (external) | 2985.9 / 23798.0 | 140.0 / 730.9 |
| Incremental build | disk0 (internal) | 7131.2 / 23737.0 | 162.9 / 740.8 |
| Incremental build | disk4 (external) | 703.8 / 9696.0 | 25.7 / 306.0 |
| Tests | disk0 (internal) | 12425.2 / 39082.0 | 249.6 / 936.7 |
| Tests | disk4 (external) | 1228.6 / 26279.0 | 17.7 / 276.1 |

Spotlight is the busiest of the two during builds and tests: up to four cores and 674 MB at its
peak, while fseventsd stays under half a core and 14 MB.

## On the worktree volume, and what changed

Same Mac (Apple M3 Pro, 18 GB, macOS 26.6.2), same commit `e7680bc54ad2`. Folder
`/Volumes/AlondraWorktrees/bench-volume`, 14 December 2026. The change is volume minus system disk.

`git worktree add`: median 3.45 s (min 3.25, max 8.8, 5 runs). Before 4.04 s: 0.59 s faster (-14.6 %).

| Run | Bazel time, before → after | fseventsd CPU mean, before → after | fseventsd CPU peak | Spotlight CPU mean | Spotlight CPU peak | Spotlight memory mean |
|---|---|---|---|---|---|---|
| Clean build | 40.8 → 70.8 s (+30.0 s, +73.5 %) | 8.2 → 15.4 % (+7.2) | 33.6 → 54.7 % (+21.1) | 14.2 → 5.8 % (-8.4) | 39.9 → 27.5 % (-12.4) | 86.9 → 27.0 MB (-59.9) |
| Incremental build | 288.7 → 299.5 s (+10.8 s, +3.8 %) | 1.3 → 6.6 % (+5.3) | 26.4 → 36.9 % (+10.5) | 14.5 → 2.8 % (-11.7) | 375.4 → 21.0 % (-354.4) | 112.2 → 22.3 MB (-89.9) |
| Tests | 502.5 → 913.9 s (+411.4 s, +81.9 %) | 2.9 → 5.4 % (+2.5) | 37.4 → 61.8 % (+24.4) | 18.2 → 4.2 % (-14.0) | 413.5 → 50.5 % (-363.0) | 317.4 → 42.7 MB (-274.7) |

fseventsd memory stays between 5 and 15 MB in both runs (mean 7.8 → 9.1, 5.4 → 8.5 and 7.6 → 10.0 MB).

| Run | Disk | Transfers/s (mean / peak) | MB/s (mean / peak) |
|---|---|---|---|
| Clean build | disk0 (internal) | 6769.0 / 25618.0 | 113.1 / 542.2 |
| Clean build | disk6 (Bazel output base) | 2849.2 / 19559.0 | 146.3 / 781.1 |
| Incremental build | disk0 (internal) | 3780.4 / 19825.0 | 38.5 / 455.4 |
| Incremental build | disk6 (Bazel output base) | 458.3 / 9633.0 | 25.2 / 284.6 |
| Tests | disk0 (internal) | 7992.3 / 70637.0 | 76.8 / 763.3 |
| Tests | disk6 (Bazel output base) | 567.0 / 27825.0 | 12.8 / 983.6 |

The other two disks stayed idle. Disk numbers were reassigned since the baseline (the Bazel output
base was `disk4` then, and is `disk6` now), so the disks are not compared row by row.

### Reading this

- **Spotlight works far less on the volume.** Its mean CPU falls by 8 to 14 points, its peak during
  the incremental build and the tests from about four cores to a fifth and a half of one, and its
  memory by 60 to 275 MB. This is what the volume was made for.
- **fseventsd works more**, not less: its mean CPU rises by 2.5 to 7 points and its peak by 10 to
  24, still under one core. Its memory is the same. Leaving `.fseventsd/no_log` was not an option
  (see `worktrees.md`), so this is the cost of the volume.
- **Builds are not faster.** The incremental build is 3.8 % slower, within the noise this Mac shows
  (two runs on the system disk differed by 88 s on the clean build). The clean build is 30 s slower
  but mostly fetches from caches, so it varies the most.
- **The tests row is not comparable.** At this commit, with today's toolchain, `bazelisk test //...`
  exits with status 1: `//:plugin_mod_test` fails and seven Apple libraries do not build, so the run
  ends after the rest finished. The baseline ran the test targets the old check list named, and all
  passed. The 913.9 s is a measurement of a different set of targets, not of the volume.

## Sharing files with another worktree
<!-- implements: worktree-volume/shared-files -->

Same Mac, on the worktree volume, 28 December 2026, commit `d03f77b39999`. Alondra's own code made and
deleted each worktree. Five rounds of the three ways, one at a time and in a different order each round,
with other builds at work on the Mac (load 7 to 14).

- **In full**: git writes every file, as before.
- **From the closest**: files shared with an open worktree 25 files away from the commit.
- **From a far one**: files shared with one 3,897 files away, the farthest one open.

| Way | Space only it uses | Space the volume grew | Time, median (min to max) |
|---|---|---|---|
| In full | 1,138 MB | 1,143 MB | 8.8 s (6.7 to 11.7) |
| From the closest | 1 MB | 4 MB | 8.1 s (7.0 to 8.8) |
| From a far one | 632 MB | 636 MB | 9.2 s (5.6 to 10.9) |

The space is what counts: the sum of what macOS says no clone shares, and, in one more worktree of each
way, how much the used space of the volume grew. The times are the same within the noise: sharing does not
make a worktree faster, because git still reads all of it to check it.

Cloning one file at a time, with nothing read ahead, was slower than writing in full: a median of 2.5 s
more, round by round, over five rounds. Cloning and reading with four threads was 2.6 s faster in the same
rounds.
