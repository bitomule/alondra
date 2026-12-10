#!/usr/bin/env python3
"""The round measurement counts parallel actions once and splits a profile into analysis, compiling and tests."""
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


if __name__ == "__main__":
    unittest.main()
