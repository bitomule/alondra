#!/usr/bin/env python3
"""Every iOS test in the checkout runs on a simpool runner, and the guard catches each way around it."""
import os
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import simpool_runner

SIMPOOL = 'load("@simpool//:simpool_ios_test_runner.bzl", "simpool_ios_test_runner")\nsimpool_ios_test_runner(name = "pooled")\n'


def checkout():
    """The checkout as this test declares it: the `tree` targets in its data, read from its runfiles."""
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


class CheckoutTest(unittest.TestCase):
    def test_every_ios_test_in_the_checkout_runs_on_simpool(self):
        problems = simpool_runner.problems(checkout())
        self.assertEqual(problems, [], "\n" + "\n".join(problems))


class GuardTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        for package, text in (("pool", SIMPOOL), ("app", "")):
            (self.root / package).mkdir()
            (self.root / package / "BUILD.bazel").write_text(text)

    def problems(self, build, file="BUILD.bazel"):
        (self.root / "app" / file).write_text(build)
        return simpool_runner.problems(self.root)

    def assert_refused(self, build, file="BUILD.bazel"):
        self.assertEqual(len(self.problems(build, file)), 1, build)

    def test_a_simpool_runner_passes_from_its_package_and_from_another(self):
        self.assertEqual(self.problems('ios_ui_test(name = "a", runner = "//pool:pooled")\n'
                                       'ios_unit_test_suite(name = "b", runners = ["//pool:pooled"])\n'), [])
        (self.root / "pool" / "BUILD.bazel").write_text(SIMPOOL + 'ios_unit_test(name = "a", runner = ":pooled")\n')
        self.assertEqual(simpool_runner.problems(self.root), [])

    def test_any_other_runner_is_refused(self):
        self.assert_refused('ios_xctestrun_runner(name = "own")\nios_ui_test(name = "a", runner = ":own")\n')

    def test_the_default_runner_is_refused(self):
        self.assert_refused('ios_unit_test(name = "a")\n')

    def test_a_function_that_only_borrows_the_name_is_not_simpool(self):
        self.assert_refused('simpool_ios_test_runner(name = "fake")\nios_unit_test(name = "a", runner = ":fake")\n')

    def test_a_suite_with_one_other_runner_is_refused(self):
        self.assert_refused('ios_ui_test_suite(name = "a", runners = ["//pool:pooled", ":own"])\n')

    def test_an_aliased_rule_is_still_checked(self):
        self.assert_refused('load("@rules//:ios.bzl", t = "ios_unit_test")\nt(name = "a")\n')

    def test_a_rule_passed_around_is_refused(self):
        self.assert_refused('load("@rules//:ios.bzl", "ios_unit_test")\nrun = ios_unit_test\n')

    def test_a_macro_that_forwards_the_runner_is_refused(self):
        self.assert_refused('def wrap(name, **kwargs):\n    ios_unit_test(name = name, **kwargs)\n', "macro.bzl")


if __name__ == "__main__":
    unittest.main()
