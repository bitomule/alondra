#!/usr/bin/env python3
"""How long a validation round takes, suite by suite, in each compilation mode.

`python3 tools/measure_round.py [--mode NAME ...] [--out FILE] [--no-edit]`; `make measure-round`
runs it. For each mode it empties the checkout's Bazel outputs, then runs one representative
suite at a time through the queue (`bazelisk` is bazelqueue's front): first cold, with fresh
incremental state and no remote cache, then again after an edit of `crates/domain-model`, which
every suite depends on. Each invocation keeps its own Bazel profile, and the table gives per suite
the whole run, analysis, compiling (Rustc and Clippy), tests and the wait in the queue. The edit is
put back exactly as it was, also when interrupted. The report holds no path and no name.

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
COLD = ["--//bazel/incremental=false", "--remote_cache="]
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


def machine_state():
    status = subprocess.run(["bazelqueue", "status"], capture_output=True, text=True).stdout.splitlines()
    return {"load": round(os.getloadavg()[0], 1), "queue": [line for line in status[:2]]}


def invoke(verb, flags, target, profile):
    started = time.monotonic()
    state = machine_state()
    result = subprocess.run(
        [BAZEL, verb, f"--profile={profile}", "--test_output=errors", *flags, "--", target],
        capture_output=True, text=True,
    )
    output = result.stdout + result.stderr
    wall = time.monotonic() - started
    summary = SUMMARY.search(output)
    queued = ran = None
    if summary and Path(summary.group(1)).is_file():
        recorded = json.loads(Path(summary.group(1)).read_text())
        queued, ran = recorded["queued_ms"] / 1000, recorded["ran_ms"] / 1000
    row = {"exit": result.returncode, "total": ran if ran is not None else wall, "queued": queued if queued is not None else 0.0, **state}
    if Path(profile).is_file():
        row |= profile_times(profile)
    return row, output


def measure_mode(name, flags, edit, mark):
    rows = {}
    for phase in ["cold"] + (["edit"] if edit else []):
        if phase == "edit":
            original = Path(EDITED_FILE).read_text()
            Path(EDITED_FILE).write_text(edited(original, ".rs", time.time_ns() % 10**9))
        try:
            for suite, target in SUITES.items():
                profile = PROFILES / f"{name}-{phase}-{suite}.json.gz"
                row, output = invoke("test", flags + COLD, target, profile)
                rows[(phase, suite)] = row
                mark(name, phase, suite, row, output)
        finally:
            if phase == "edit":
                Path(EDITED_FILE).write_text(original)
    return rows


def table(results):
    header = "| mode | state | suite | total s | analysis s | compile s | tests s | queue wait s | exit |\n|---|---|---|---|---|---|---|---|---|"
    lines = [header]
    for mode, rows in results.items():
        for phase in ["cold", "edit"]:
            suites = [(suite, rows[(phase, suite)]) for suite in SUITES if (phase, suite) in rows]
            for suite, row in suites:
                lines.append(f"| {mode} | {phase} | {suite} | {row['total']:.0f} | {row.get('analysis', 0):.0f} | {row.get('compile', 0):.0f} | {row.get('tests', 0):.0f} | {row['queued']:.0f} | {row['exit']} |")
            if suites:
                total = sum(row["total"] for _, row in suites)
                lines.append(f"| {mode} | {phase} | **round** | **{total:.0f}** | {sum(r.get('analysis', 0) for _, r in suites):.0f} | {sum(r.get('compile', 0) for _, r in suites):.0f} | {sum(r.get('tests', 0) for _, r in suites):.0f} | {sum(r['queued'] for _, r in suites):.0f} | |")
    return "\n".join(lines)


def machine_lines(results):
    lines = ["", "Machine at the start of each invocation (load average, queue capacity and reservation):"]
    for mode, rows in results.items():
        for (phase, suite), row in rows.items():
            lines.append(f"- {mode} {phase} {suite}: load {row['load']}; {' / '.join(row['queue'])}")
    return "\n".join(lines)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--mode", action="append", choices=list(MODES), help="a mode to measure; all of them by default")
    parser.add_argument("--out", help="write the table here as well as printing it")
    parser.add_argument("--no-edit", action="store_true", help="skip the pass after editing domain-model")
    args = parser.parse_args(argv)
    PROFILES.mkdir(parents=True, exist_ok=True)
    (PROFILES.parent / ".gitignore").write_text("*\n")
    results = {}

    def mark(mode, phase, suite, row, output):
        print(f"{mode} {phase} {suite}: {row['total']:.0f}s (queue {row['queued']:.0f}s) exit {row['exit']}", flush=True)
        if row["exit"] != 0:
            print(output[-1500:], file=sys.stderr)

    for name in args.mode or list(MODES):
        subprocess.run([BAZEL, "clean"], check=True, capture_output=True)
        results[name] = measure_mode(name, MODES[name], not args.no_edit, mark)
    report = table(results) + "\n" + machine_lines(results)
    print(report)
    if args.out:
        Path(args.out).write_text(report + "\n")
    if PROFILES.exists() and not args.out:
        shutil.rmtree(PROFILES, ignore_errors=True)


if __name__ == "__main__":
    main(sys.argv[1:])
