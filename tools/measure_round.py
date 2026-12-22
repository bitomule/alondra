#!/usr/bin/env python3
"""How long a validation round takes, suite by suite, in each compilation mode.

`python3 tools/measure_round.py [--mode NAME ...] [--out FILE] [--no-edit]`; `make measure-round`
runs it. For each mode it empties the checkout's Bazel outputs, then runs one representative
suite at a time through the queue (`bazelisk` is bazelqueue's front): first cold, with fresh
incremental state and no remote cache, then again after an edit of `crates/domain-model`, which
every suite depends on. Each invocation keeps its own Bazel profile, and the table gives per suite
the whole run, analysis, compiling (Rustc and Clippy), tests and the wait in the queue. The edit is
put back exactly as it was, also when interrupted. The report holds no path and no name.

`--warm` measures without emptying anything: a first pass fills what the configuration needs, then
`--repeat` passes with no change and one after the edit. `--variant` adds a set of Bazel flags to the
measured configuration, `--extra` any flag, `--target NAME=LABEL` and `--edit-file` measure another
workspace (run from its root), `--rerun-tests` makes every invocation run its tests again through a new
`--test_env` value without recompiling, and `--sample-memory` adds the peak of the Mac's used memory
during each invocation.

Run it outside Bazel, as a plain program: under the queue a `bazel run` would hold the slot for the
whole round.
"""
import argparse
import gzip
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from edit_bench import edited  # noqa: E402

BAZEL = os.environ.get("BAZEL", "bazelisk")
SUITES = {
    "views_test": "//crates/views:views_test",
    "domain_rules_test": "//crates/domain-rules:domain_rules_test",
    "engine_sdk_engine_test": "//crates/engine-sdk:engine_sdk_engine_test",
    "cli_tui_test": "//crates/cli-tui:cli_tui_test",
    "scenarios_test": "//crates/scenarios:scenarios_test",
}
EDITED_FILE = "crates/domain-model/src/checklist.rs"
RUSTC_FLAGS = "--@rules_rust//rust/settings:extra_rustc_flags="
# The repository's `.bazelrc` already compiles the Rust of tests at opt-level 0, so each mode
# states its own rustc flags: an empty list is the plain compilation mode.
MODES = {
    "opt": ["-c", "opt", RUSTC_FLAGS],
    "fastbuild": ["-c", "fastbuild", RUSTC_FLAGS],
    "fastbuild-opt1": ["-c", "fastbuild", RUSTC_FLAGS + "-Copt-level=1"],
    "opt-rust-level0": ["-c", "opt", RUSTC_FLAGS + "-Copt-level=0"],
}
# The configuration of the repository as it is, for `--variant` and `--warm` runs.
CURRENT = "current"
VARIANTS = {
    "base": [],
    "no-runfile-links": ["--nobuild_runfile_links"],
    "no-check-files": ["--noexperimental_check_output_files", "--noexperimental_check_external_repository_files"],
    "no-runfile-links-no-check-files": [
        "--nobuild_runfile_links",
        "--noexperimental_check_output_files",
        "--noexperimental_check_external_repository_files",
    ],
}
COLD = ["--//bazel/incremental=false", "--remote_cache="]
RERUN_ENV = "MEASURE_ROUND_RUN"
SUMMARY = re.compile(r"^bazelqueue: summary (\S+)", re.M)
PROFILES = Path(".scratch") / "measure-round-profiles"


def union_seconds(intervals):
    """The wall time covered by intervals that overlap, in seconds."""
    covered, end = 0, None
    for start, finish in sorted(intervals):
        if end is None or start > end:
            covered += finish - start
            end = finish
        elif finish > end:
            covered += finish - end
            end = finish
    return covered / 1e6


def profile_times(profile):
    """Analysis, compiling and test seconds of a Bazel JSON profile. Analysis is the time from the
    start of loading to the first action; compiling and tests are the wall time actions of that
    kind were running, parallel ones counted once."""
    with gzip.open(profile, "rt") as file:
        data = json.load(file)
    events = data["traceEvents"] if isinstance(data, dict) else data
    actions = [e for e in events if e.get("cat") == "action processing" and e.get("ph") == "X"]
    marker = next((e["ts"] for e in events if e.get("cat") == "build phase marker" and e["name"].startswith("Load, analyze")), 0)
    first = min((e["ts"] for e in actions), default=None)
    interval = lambda kinds: [(e["ts"], e["ts"] + e["dur"]) for e in actions if e.get("args", {}).get("mnemonic") in kinds]
    return {
        "analysis": ((first - marker) / 1e6) if first is not None else 0.0,
        "compile": union_seconds(interval({"Rustc", "Clippy"})),
        "tests": union_seconds(interval({"TestRunner"})),
    }


def used_memory_bytes(vm_stat_output):
    """Active, wired and compressed memory in a `vm_stat` output, in bytes: what the Mac cannot hand out
    without paging."""
    size = int(re.search(r"page size of (\d+) bytes", vm_stat_output).group(1))
    pages = {name: int(count) for name, count in re.findall(r"^\"?([A-Za-z ]+?)\"?:\s+(\d+)\.", vm_stat_output, re.M)}
    used = pages["Pages active"] + pages["Pages wired down"] + pages["Pages occupied by compressor"]
    return used * size


class MemoryPeak:
    """The highest used memory seen once a second while a `with` block runs."""

    def __init__(self, read=lambda: subprocess.run(["vm_stat"], capture_output=True, text=True).stdout, interval=1.0):
        self.read, self.interval = read, interval
        self.start = self.peak = 0
        self.stopped = threading.Event()

    def sample(self):
        value = used_memory_bytes(self.read())
        self.peak = max(self.peak, value)
        return value

    def __enter__(self):
        self.start = self.sample()
        self.thread = threading.Thread(target=self.watch, daemon=True)
        self.thread.start()
        return self

    def watch(self):
        while not self.stopped.wait(self.interval):
            self.sample()

    def __exit__(self, *_):
        self.stopped.set()
        self.thread.join()
        self.sample()


def machine_state():
    status = subprocess.run(["bazelqueue", "status"], capture_output=True, text=True).stdout.splitlines()
    return {"load": round(os.getloadavg()[0], 1), "queue": [line for line in status[:2]]}


def invoke(verb, flags, target, profile, sample_memory=False):
    started = time.monotonic()
    state = machine_state()
    command = [BAZEL, verb, f"--profile={profile}", "--test_output=errors", *flags, "--", target]
    if sample_memory:
        with MemoryPeak() as memory:
            result = subprocess.run(command, capture_output=True, text=True)
    else:
        memory, result = None, subprocess.run(command, capture_output=True, text=True)
    output = result.stdout + result.stderr
    wall = time.monotonic() - started
    summary = SUMMARY.search(output)
    queued = ran = None
    if summary and Path(summary.group(1)).is_file():
        recorded = json.loads(Path(summary.group(1)).read_text())
        queued, ran = recorded["queued_ms"] / 1000, recorded["ran_ms"] / 1000
    row = {"exit": result.returncode, "total": ran if ran is not None else wall, "queued": queued if queued is not None else 0.0, **state}
    if memory:
        row |= {"memory_start_gb": memory.start / 2**30, "memory_peak_gb": memory.peak / 2**30}
    if Path(profile).is_file():
        row |= profile_times(profile)
    return row, output


def phases(warm, edit, repeat):
    """The passes of one configuration, in order: cold, or a warm-up and `repeat` passes with no change;
    then one after the edit."""
    first = ["warm"] + [f"unchanged{n}" for n in range(1, repeat + 1)] if warm else ["cold"]
    return first + (["edit"] if edit else [])


class Runs:
    """A new `--test_env` value per invocation, so its tests run again while nothing is recompiled."""

    def __init__(self, enabled):
        self.enabled, self.count = enabled, 0

    def flags(self):
        if not self.enabled:
            return []
        self.count += 1
        return [f"--test_env={RERUN_ENV}={time.time_ns()}-{self.count}"]


def measure_mode(name, flags, edit, mark, suites=None, edited_file=EDITED_FILE, warm=False, repeat=3,
                 verb="test", runs=None, sample_memory=False):
    suites = suites or SUITES
    runs = runs or Runs(False)
    rows = {}
    for phase in phases(warm, edit, repeat):
        if phase == "edit":
            original = Path(edited_file).read_text()
            Path(edited_file).write_text(edited(original, Path(edited_file).suffix, time.time_ns() % 10**9))
        try:
            for suite, target in suites.items():
                profile = PROFILES / f"{name}-{phase}-{suite}.json.gz"
                invocation = flags + ([] if warm else COLD) + runs.flags()
                row, output = invoke(verb, invocation, target, profile, sample_memory)
                rows[(phase, suite)] = row
                mark(name, phase, suite, row, output)
        finally:
            if phase == "edit":
                Path(edited_file).write_text(original)
    return rows


def table(results, suites=None):
    suites = suites or SUITES
    memory = any("memory_peak_gb" in row for rows in results.values() for row in rows.values())
    header = "| mode | state | suite | total s | analysis s | compile s | tests s | queue wait s |" + (" memory peak GB |" if memory else "") + " exit |"
    lines = [header, "|" + "---|" * (header.count("|") - 1)]
    for mode, rows in results.items():
        for phase in dict.fromkeys(phase for phase, _ in rows):
            measured = [(suite, rows[(phase, suite)]) for suite in suites if (phase, suite) in rows]
            for suite, row in measured:
                peak = f" {row['memory_peak_gb']:.1f} |" if memory else ""
                lines.append(f"| {mode} | {phase} | {suite} | {row['total']:.0f} | {row.get('analysis', 0):.0f} | {row.get('compile', 0):.0f} | {row.get('tests', 0):.0f} | {row['queued']:.0f} |{peak} {row['exit']} |")
            if len(measured) > 1:
                total = sum(row["total"] for _, row in measured)
                peak = f" {max(row.get('memory_peak_gb', 0) for _, row in measured):.1f} |" if memory else ""
                lines.append(f"| {mode} | {phase} | **round** | **{total:.0f}** | {sum(r.get('analysis', 0) for _, r in measured):.0f} | {sum(r.get('compile', 0) for _, r in measured):.0f} | {sum(r.get('tests', 0) for _, r in measured):.0f} | {sum(r['queued'] for _, r in measured):.0f} |{peak} |")
    return "\n".join(lines)


def machine_lines(results):
    lines = ["", "Machine at the start of each invocation (load average, queue capacity and reservation):"]
    for mode, rows in results.items():
        for (phase, suite), row in rows.items():
            lines.append(f"- {mode} {phase} {suite}: load {row['load']}; {' / '.join(row['queue'])}")
    return "\n".join(lines)


def configurations(modes, variants, extra):
    """Name and flags of each configuration to measure: every mode, or the repository's own one when only
    variants are named, with each variant's flags and the extra flags."""
    names = modes or ([CURRENT] if variants else list(MODES))
    chosen = {}
    for mode in names:
        for variant in variants or [None]:
            name = mode if variant is None else (variant if mode == CURRENT else f"{mode}+{variant}")
            chosen[name] = MODES.get(mode, []) + (VARIANTS[variant] if variant else []) + list(extra)
    return chosen


def suite_map(targets):
    return dict(target.split("=", 1) for target in targets) if targets else SUITES


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--mode", action="append", choices=list(MODES) + [CURRENT], help="a mode to measure; all of them by default")
    parser.add_argument("--variant", action="append", choices=list(VARIANTS), help="a set of flags to measure on top of each mode")
    parser.add_argument("--extra", action="append", default=[], help="a flag every invocation gets")
    parser.add_argument("--target", action="append", help="NAME=LABEL to measure instead of the round's suites")
    parser.add_argument("--edit-file", default=EDITED_FILE, help="the file the edit pass changes")
    parser.add_argument("--verb", default="test", choices=["test", "build"])
    parser.add_argument("--warm", action="store_true", help="keep the outputs: a warm-up, then passes with no change")
    parser.add_argument("--repeat", type=int, default=3, help="passes with no change in a warm run")
    parser.add_argument("--rerun-tests", action="store_true", help="run the tests again in every invocation")
    parser.add_argument("--sample-memory", action="store_true", help="the peak of the Mac's used memory per invocation")
    parser.add_argument("--out", help="write the table here as well as printing it")
    parser.add_argument("--no-edit", action="store_true", help="skip the pass after the edit")
    args = parser.parse_args(argv)
    PROFILES.mkdir(parents=True, exist_ok=True)
    (PROFILES.parent / ".gitignore").write_text("*\n")
    suites = suite_map(args.target)
    runs = Runs(args.rerun_tests)
    results = {}

    def mark(mode, phase, suite, row, output):
        print(f"{mode} {phase} {suite}: {row['total']:.0f}s (queue {row['queued']:.0f}s) exit {row['exit']}", flush=True)
        if row["exit"] != 0:
            print(output[-1500:], file=sys.stderr)

    for name, flags in configurations(args.mode, args.variant, args.extra).items():
        if not args.warm:
            subprocess.run([BAZEL, "clean"], check=True, capture_output=True)
        results[name] = measure_mode(name, flags, not args.no_edit, mark, suites, args.edit_file, args.warm,
                                     args.repeat, args.verb, runs, args.sample_memory)
    report = table(results, suites) + "\n" + machine_lines(results)
    print(report)
    if args.out:
        Path(args.out).write_text(report + "\n")
    if PROFILES.exists() and not args.out:
        shutil.rmtree(PROFILES, ignore_errors=True)


if __name__ == "__main__":
    main(sys.argv[1:])
