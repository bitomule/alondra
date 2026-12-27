#!/usr/bin/env python3
"""How the all-tests extension runs every test: a fake Bazel on a fake clock. No Bazel, no sleeping."""

import importlib.util
import json
from importlib.machinery import SourceFileLoader
from pathlib import Path
import signal
import unittest

EXE = Path(__file__).resolve().with_name("probata-all-tests")
loader = SourceFileLoader("probata_all_tests", str(EXE))
module_spec = importlib.util.spec_from_loader("probata_all_tests", loader)
extension = importlib.util.module_from_spec(module_spec)
loader.exec_module(extension)


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


def finished(code=0):
    return {"id": {"buildFinished": {}}, "finished": {"exitCode": {"code": code} if code else {}}}


STARTED = {"id": {"started": {}}}


class FakeBazel:
    """Writes `events` (time, event) to the report as the clock passes them and exits with `code`
    at `exit_at`; `None` never exits by itself. An interrupt stops it unless `stubborn`."""

    def __init__(self, clock, argv, events, exit_at, code=0, stubborn=False):
        self.clock, self.argv, self.events, self.exit_at, self.code = clock, argv, list(events), exit_at, code
        self.stubborn, self.signals, self.returncode = stubborn, [], None
        self.report = Path(next(a.split("=", 1)[1] for a in argv if a.startswith("--build_event_json_file=")))

    def poll(self):
        while self.events and self.events[0][0] <= self.clock.now:
            _, event = self.events.pop(0)
            with self.report.open("a") as f:
                f.write(json.dumps(event) + "\n")
        if self.returncode is None and self.exit_at is not None and self.clock.now >= self.exit_at:
            self.returncode = self.code
        return self.returncode

    def killpg(self, sig):
        self.signals.append(sig)
        if sig == signal.SIGKILL or not self.stubborn:
            self.returncode = -sig


CHECKS = [{"id": "legacy/all-tests/runs-every-test[all-tests]"}, {"id": "legacy/boundary/names-no-dependency[all-tests]"}]


class AllTests(unittest.TestCase):
    def setUp(self):
        self.clock = Clock()
        self.task = extension.resolve({"checks": CHECKS})[0]

    def run_with(self, events, exit_at, code=0, stubborn=False, limit=None):
        def popen(argv, **_):
            self.bazel = FakeBazel(self.clock, argv, events, exit_at, code, stubborn)
            return self.bazel
        return extension.run(self.task, limit=limit, popen=popen, clock=self.clock, sleep=self.clock.sleep)

    def test_every_check_is_one_task_that_runs_the_whole_repository(self):
        self.assertEqual(self.task["satisfies"], sorted(check["id"] for check in CHECKS))
        self.run_with([(1, finished())], exit_at=1)
        self.assertEqual(self.bazel.argv[:2], ["bazelisk", "test"])
        self.assertEqual(self.bazel.argv[-1], "//...")

    def test_a_queue_wait_over_the_limit_still_records_a_pass(self):
        evidence = self.run_with([(100, STARTED), (105, finished())], exit_at=105, limit=10)
        results = extension.assess(self.task, evidence)
        self.assertEqual([result["passed"] for result in results], [True, True])
        self.assertEqual(self.bazel.signals, [])

    def test_tests_over_the_limit_are_cut_and_record_nothing(self):
        with self.assertRaisesRegex(ValueError, "ran more than 10s.*queue wait not counted.*nothing recorded"):
            self.run_with([(100, STARTED)], exit_at=None, limit=10)
        self.assertGreater(self.clock.now, 110)
        self.assertLess(self.clock.now, 111)
        self.assertEqual(self.bazel.signals, [signal.SIGINT])

    def test_a_bazel_that_ignores_the_interrupt_is_killed(self):
        with self.assertRaisesRegex(ValueError, "nothing recorded"):
            self.run_with([(0, STARTED)], exit_at=None, limit=5, stubborn=True)
        self.assertEqual(self.bazel.signals, [signal.SIGINT, signal.SIGKILL])

    def test_a_failing_test_fails_every_check(self):
        evidence = self.run_with([(1, STARTED), (2, finished(3))], exit_at=2, code=3)
        results = extension.assess(self.task, evidence)
        self.assertEqual([result["passed"] for result in results], [False, False])
        self.assertIn("failed", results[0]["detail"])

    def test_a_build_failure_records_nothing(self):
        with self.assertRaisesRegex(ValueError, "exited 1 .*nothing recorded"):
            self.run_with([(1, finished(1))], exit_at=1, code=1)

    def test_a_truncated_report_records_nothing(self):
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.run_with([(1, STARTED)], exit_at=2)
        with self.assertRaisesRegex(ValueError, "without usable test results"):
            self.run_with([], exit_at=2)

    def test_evidence_that_is_not_an_exit_of_bazel_is_refused(self):
        with self.assertRaisesRegex(ValueError, "invalid test evidence"):
            extension.assess(self.task, {"exit": 1})


if __name__ == "__main__":
    unittest.main()
