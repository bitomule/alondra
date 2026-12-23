#!/usr/bin/env python3
"""What the clippy check asks of Bazel and how it reads its exit code."""

import importlib.machinery
import importlib.util
from pathlib import Path
import subprocess
import unittest

HERE = Path(__file__).resolve().parent
loader = importlib.machinery.SourceFileLoader("probata_clippy", str(HERE / "probata-clippy"))
clippy = importlib.util.module_from_spec(importlib.util.spec_from_loader("probata_clippy", loader))
loader.exec_module(clippy)


class ClippyCheckTests(unittest.TestCase):
    def setUp(self):
        self.task = clippy.resolve({"checks": [{"id": "a[lint]"}]})[0]
        self.argv = None

    def bazel(self, code):
        def call(argv, **_):
            self.argv = argv
            return subprocess.CompletedProcess(argv, code, stdout=b"")
        return clippy.run(self.task, call=call)

    # spec: ci/forbidden-methods/a-forbidden-method-fails-the-check [unit]
    def test_one_build_of_every_rust_target_with_the_lint_config(self):
        self.bazel(0)
        self.assertEqual(self.argv, ["bazelisk", "build", "--config=lint", "--output_groups=clippy_checks", "--build_manual_tests", "//crates/...", "//tools/...", "//bazel/..."])

    # spec: ci/forbidden-methods/a-forbidden-method-fails-the-check [unit]
    def test_a_build_that_fails_fails_every_rule(self):
        self.assertEqual([r["passed"] for r in clippy.assess(self.task, self.bazel(0))], [True])
        self.assertEqual([r["passed"] for r in clippy.assess(self.task, self.bazel(1))], [False])

    # spec: ci/forbidden-methods/a-forbidden-method-fails-the-check [unit]
    def test_a_bazel_that_did_not_finish_the_build_records_nothing(self):
        for code in (2, 8, 37, -9):
            with self.assertRaises(ValueError):
                self.bazel(code)


if __name__ == "__main__":
    unittest.main()
