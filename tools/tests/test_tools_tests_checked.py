#!/usr/bin/env python3
"""The tests //... leaves out are the ones listed beside this test, and the rest owner runs the rest."""
import os
from pathlib import Path
import re
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]


def targets(text):
    return sorted(line.strip() for line in text.splitlines() if line.strip() and not line.startswith("#"))


def differences(tagged, listed):
    problems = [f'{target} is tagged "manual" and missing from the list' for target in sorted(set(tagged) - set(listed))]
    problems += [f'{target} is listed but not tagged "manual"' for target in sorted(set(listed) - set(tagged))]
    return problems


def strings(text):
    return re.findall(r'"([^"]*)"', text)


def boundary_of_legacy():
    return (ROOT / "specs/legacy/boundary.toml").read_text()


def ignored_by_the_specs():
    text = (ROOT / "alondra.toml").read_text()
    return strings(re.search(r"^ignore = \[(.*)\]$", text, re.MULTILINE).group(1))


class ManualTests(unittest.TestCase):
    # spec: legacy/all-tests/manual-tests-are-listed [all-tests]
    def test_the_tests_tagged_manual_are_the_listed_ones(self):
        tagged = targets(Path(os.environ["MANUAL_TESTS"]).read_text())
        listed = targets(Path(os.environ["MANUAL_TESTS_LIST"]).read_text())
        self.assertEqual(differences(tagged, listed), [])
        self.assertIn("//crates/alondrad:codex_adoption_process_test", listed)
        self.assertIn("//crates/engine-sdk:engine_sdk_host_test", listed)

    # spec: legacy/all-tests/a-new-manual-test-is-reported [all-tests]
    def test_a_test_tagged_manual_that_the_list_does_not_name_is_reported(self):
        self.assertEqual(differences(["//tools:example_test"], []), ['//tools:example_test is tagged "manual" and missing from the list'])

    # spec: legacy/all-tests/a-listed-test-that-runs-is-reported [all-tests]
    def test_a_listed_test_that_is_no_longer_tagged_manual_is_reported(self):
        self.assertEqual(differences([], ["//tools:example_test"]), ['//tools:example_test is listed but not tagged "manual"'])


class TheRest(unittest.TestCase):
    # spec: legacy/all-tests/runs-every-test [all-tests]
    def test_the_suite_is_bazelisk_test_of_the_whole_repository(self):
        suite = boundary_of_legacy().split("[[suite]]")[1]
        self.assertEqual(strings(re.search(r"^run = \[(.*)\]$", suite, re.MULTILINE).group(1)), ["bazelisk", "test", "//..."])

    # spec: legacy/boundary/names-no-dependency [all-tests]
    def test_the_rest_owner_owns_the_rest_and_names_no_dependency(self):
        header = boundary_of_legacy().split("[[suite]]")[0]
        keys = re.findall(r"^(\w+) *=", header, re.MULTILINE)
        self.assertIn("owns_rest = true", header)
        self.assertNotIn("owns", keys)
        self.assertEqual(re.search(r"^depends_on = (\[.*\])$", header, re.MULTILINE).group(1), "[]")

    # spec: legacy/boundary/version-files-are-part-of-the-rest [all-tests]
    def test_only_generated_files_are_ignored(self):
        self.assertEqual(
            ignored_by_the_specs(),
            ["Cargo.lock", "MODULE.bazel.lock", "Package.resolved", "agent-host/pnpm-lock.yaml", "web/package-lock.json"],
        )


if __name__ == "__main__":
    unittest.main()
