#!/usr/bin/env python3
"""The round measurement counts parallel actions once, splits a profile into analysis, compiling and tests,
reads the Mac's used memory, and builds the configurations and passes it is asked for."""
import gzip
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

path = Path(__file__).resolve().parents[1] / "measure_round.py"
spec = importlib.util.spec_from_file_location("measure_round", path)
measure = importlib.util.module_from_spec(spec)
spec.loader.exec_module(measure)


def action(mnemonic, start, duration):
    return {"cat": "action processing", "ph": "X", "ts": start * 1_000_000, "dur": duration * 1_000_000, "args": {"mnemonic": mnemonic}}


class MeasureRoundTest(unittest.TestCase):
    def test_overlapping_intervals_count_once(self):
        self.assertEqual(measure.union_seconds([(0, 4_000_000), (2_000_000, 6_000_000), (10_000_000, 11_000_000)]), 7.0)

    def test_a_profile_splits_into_analysis_compiling_and_tests(self):
        events = [
            {"cat": "build phase marker", "name": "Load, analyze dependencies and build artifacts", "ts": 0},
            action("Rustc", 3, 10),
            action("Clippy", 5, 12),
            action("TestRunner", 20, 5),
        ]
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory) / "profile.json.gz"
            with gzip.open(profile, "wt") as file:
                json.dump({"traceEvents": events}, file)
            times = measure.profile_times(profile)
        self.assertEqual(times, {"analysis": 3.0, "compile": 14.0, "tests": 5.0})

    def test_used_memory_is_active_wired_and_compressed_pages(self):
        vm_stat = (
            "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n"
            "Pages free:                               10.\n"
            "Pages active:                            100.\n"
            "Pages inactive:                           50.\n"
            "Pages wired down:                         20.\n"
            "Pages occupied by compressor:              5.\n"
        )
        self.assertEqual(measure.used_memory_bytes(vm_stat), 125 * 16384)

    def test_the_memory_peak_keeps_the_highest_sample(self):
        readings = iter([100, 300, 200, 150, 150, 150])
        template = "page size of 1 bytes\nPages active: {}.\nPages wired down: 0.\nPages occupied by compressor: 0.\n"
        peak = measure.MemoryPeak(read=lambda: template.format(next(readings, 150)), interval=3600)
        with peak:
            peak.sample()
            peak.sample()
        self.assertEqual((peak.start, peak.peak), (100, 300))

    def test_a_warm_run_repeats_the_unchanged_pass_before_the_edit(self):
        self.assertEqual(measure.phases(True, True, 2), ["warm", "unchanged1", "unchanged2", "edit"])
        self.assertEqual(measure.phases(False, True, 3), ["cold", "edit"])
        self.assertEqual(measure.phases(True, False, 1), ["warm", "unchanged1"])

    def test_variants_measure_the_repository_configuration_with_their_flags(self):
        chosen = measure.configurations(None, ["base", "no-runfile-links"], ["--local_resources=simulator=1"])
        self.assertEqual(chosen, {
            "base": ["--local_resources=simulator=1"],
            "no-runfile-links": ["--nobuild_runfile_links", "--local_resources=simulator=1"],
        })
        self.assertEqual(list(measure.configurations(None, None, [])), list(measure.MODES))
        self.assertEqual(measure.configurations(["opt"], ["no-check-files"], [])["opt+no-check-files"],
                         measure.MODES["opt"] + measure.VARIANTS["no-check-files"])

    def test_every_rerun_gets_a_new_test_env_value(self):
        runs = measure.Runs(True)
        first, second = runs.flags(), runs.flags()
        self.assertTrue(first[0].startswith(f"--test_env={measure.RERUN_ENV}="))
        self.assertNotEqual(first, second)
        self.assertEqual(measure.Runs(False).flags(), [])

    def test_targets_replace_the_round_suites(self):
        self.assertEqual(measure.suite_map(["app=//App:Tests"]), {"app": "//App:Tests"})
        self.assertEqual(measure.suite_map(None), measure.SUITES)

    def test_the_table_lists_every_pass_in_order_with_the_memory_peak(self):
        row = {"exit": 0, "total": 10.0, "queued": 1.0, "load": 1.0, "queue": [], "memory_peak_gb": 20.0}
        rows = {("warm", "a"): row, ("unchanged1", "a"): row, ("unchanged1", "b"): row | {"memory_peak_gb": 22.0}}
        report = measure.table({"base": rows}, {"a": "//:a", "b": "//:b"}).splitlines()
        self.assertEqual(report[1].count("---"), report[0].count("|") - 1)
        self.assertIn("| base | warm | a | 10 | 0 | 0 | 0 | 1 | 20.0 | 0 |", report)
        self.assertIn("| base | unchanged1 | **round** | **20** | 0 | 0 | 0 | 2 | 22.0 | |", report)


if __name__ == "__main__":
    unittest.main()
