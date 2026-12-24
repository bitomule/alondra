#!/usr/bin/env python3
"""The tests //... leaves out are the ones listed beside this test."""
import os
from pathlib import Path
import unittest


def targets(text):
    return sorted(line.strip() for line in text.splitlines() if line.strip() and not line.startswith("#"))


def differences(tagged, listed):
    problems = [f'{target} is tagged "manual" and missing from the list' for target in sorted(set(tagged) - set(listed))]
    problems += [f'{target} is listed but not tagged "manual"' for target in sorted(set(listed) - set(tagged))]
    return problems


class ManualTests(unittest.TestCase):
    # spec: manual-tests/manual-tests/manual-tests-are-listed [unit]
    def test_the_tests_tagged_manual_are_the_listed_ones(self):
        tagged = targets(Path(os.environ["MANUAL_TESTS"]).read_text())
        listed = targets(Path(os.environ["MANUAL_TESTS_LIST"]).read_text())
        self.assertEqual(differences(tagged, listed), [])
        self.assertIn("//crates/alondrad:codex_adoption_process_test", listed)
        self.assertIn("//crates/engine-sdk:engine_sdk_host_test", listed)

    # spec: manual-tests/manual-tests/a-new-manual-test-is-reported [unit]
    def test_a_test_tagged_manual_that_the_list_does_not_name_is_reported(self):
        self.assertEqual(differences(["//tools:example_test"], []), ['//tools:example_test is tagged "manual" and missing from the list'])

    # spec: manual-tests/manual-tests/a-listed-test-that-runs-is-reported [unit]
    def test_a_listed_test_that_is_no_longer_tagged_manual_is_reported(self):
        self.assertEqual(differences([], ["//tools:example_test"]), ['//tools:example_test is listed but not tagged "manual"'])


if __name__ == "__main__":
    unittest.main()
