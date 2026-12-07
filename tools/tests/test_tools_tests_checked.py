#!/usr/bin/env python3
"""The tests tagged manual are the ones listed beside this test, and no suite runs the whole repository."""
import json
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


def without_comment(line):
    quoted, escaped = False, False
    for index, char in enumerate(line):
        if escaped:
            escaped = False
        elif char == "\\" and quoted:
            escaped = True
        elif char == '"':
            quoted = not quoted
        elif char == "#" and not quoted:
            return line[:index]
    return line


def read_boundary(text):
    """The TOML of a boundary: tables, arrays of tables, and keys whose values are strings, booleans,
    integers or arrays of strings. The tests run on a Python without `tomllib`."""
    root = current = {}
    lines = iter(text.splitlines())
    for raw in lines:
        line = without_comment(raw).strip()
        if not line:
            continue
        if line.startswith("[["):
            current = {}
            root.setdefault(line[2:-2].strip(), []).append(current)
            continue
        if line.startswith("["):
            current = root.setdefault(line[1:-1].strip(), {})
            continue
        key, value = (part.strip() for part in line.split("=", 1))
        while True:
            try:
                current[key] = json.loads(re.sub(r",\s*\]$", "]", value))
                break
            except json.JSONDecodeError:
                value += " " + without_comment(next(lines)).strip()
    return root


def boundary_of_legacy():
    return (ROOT / "specs/legacy/boundary.toml").read_text()


def boundaries():
    return {path.parent.name: read_boundary(path.read_text()) for path in sorted((ROOT / "specs").glob("*/boundary.toml"))}


def package_of(target):
    return target.lstrip("-").removeprefix("//").split(":", 1)[0]


def pattern_regex(pattern):
    segments = ["[^/]+(?:/[^/]+)*" if part == "**" else "[^/]*".join(map(re.escape, part.split("*"))) for part in pattern.split("/")]
    return "/".join(segments)


def owns_package(boundary, package):
    return any(re.fullmatch(pattern_regex(pattern), f"{package}/BUILD.bazel") for pattern in boundary["owns"])


def ignored_by_the_specs():
    text = (ROOT / "alondra.toml").read_text()
    return strings(re.search(r"^ignore = \[(.*)\]$", text, re.MULTILINE).group(1))


class ManualTests(unittest.TestCase):
    # spec: legacy.all-tests/manual-tests-are-listed
    def test_the_tests_tagged_manual_are_the_listed_ones(self):
        tagged = targets(Path(os.environ["MANUAL_TESTS"]).read_text())
        listed = targets(Path(os.environ["MANUAL_TESTS_LIST"]).read_text())
        self.assertEqual(differences(tagged, listed), [])
        self.assertEqual(len(listed), 16)
        self.assertIn("//crates/alondrad:codex_adoption_process_test", listed)
        self.assertIn("//crates/engine-sdk:engine_sdk_host_test", listed)

    # spec: legacy.all-tests/a-new-manual-test-is-reported
    def test_a_test_tagged_manual_that_the_list_does_not_name_is_reported(self):
        self.assertEqual(differences(["//tools:example_test"], []), ['//tools:example_test is tagged "manual" and missing from the list'])

    # spec: legacy.all-tests/a-listed-test-that-runs-is-reported
    def test_a_listed_test_that_is_no_longer_tagged_manual_is_reported(self):
        self.assertEqual(differences([], ["//tools:example_test"]), ['//tools:example_test is listed but not tagged "manual"'])


class TheRest(unittest.TestCase):
    # spec: legacy.all-tests/runs-every-test
    def test_no_suite_runs_the_whole_repository_and_each_package_runs_its_own(self):
        found = boundaries()
        generated = {id: boundary for id, boundary in found.items() if boundary.get("generated") == "make spec-components"}
        self.assertTrue(generated)
        for id, boundary in found.items():
            for suite in boundary.get("suite", []):
                self.assertNotIn("//...", suite["run"], f"{id}/{suite['id']}")
        for id, boundary in generated.items():
            for suite in boundary.get("suite", []):
                targets = [argument for argument in suite["run"] if argument.lstrip("-").startswith("//")]
                self.assertTrue(targets, id)
                for target in targets:
                    self.assertTrue(owns_package(boundary, package_of(target)), f"{id} runs {target}")

    # spec: legacy.boundary/runs-only-its-own-checks
    def test_the_rest_owner_runs_only_its_own_checks(self):
        suites = read_boundary(boundary_of_legacy())["suite"]
        self.assertEqual([suite["id"] for suite in suites], ["checks"])
        self.assertEqual(suites[0]["run"], ["bazelisk", "test", "//:all", "//tools:ci_test", "//tools:tools_tests_checked_test"])

    # spec: legacy.boundary/names-no-dependency
    def test_the_rest_owner_owns_the_rest_and_names_no_dependency(self):
        header = boundary_of_legacy().split("[[suite]]")[0]
        keys = re.findall(r"^(\w+) *=", header, re.MULTILINE)
        self.assertIn("owns_rest = true", header)
        self.assertNotIn("owns", keys)
        self.assertEqual(re.search(r"^depends_on = (\[.*\])$", header, re.MULTILINE).group(1), "[]")

    # spec: legacy.boundary/version-files-are-part-of-the-rest
    def test_only_generated_files_are_ignored(self):
        self.assertEqual(
            ignored_by_the_specs(),
            ["Cargo.lock", "MODULE.bazel.lock", "Package.resolved", "agent-host/pnpm-lock.yaml", "web/package-lock.json"],
        )


if __name__ == "__main__":
    unittest.main()
