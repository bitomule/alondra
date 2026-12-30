#!/usr/bin/env python3
# implements: ci/linux-tests
"""The lists of the tests that stay off Linux, or always run on it, cannot grow or go stale unnoticed."""
import ast
import os
from pathlib import Path
import re
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
# The tests that did not compile on Linux when the lists were made. The list only shrinks from here.
UNBUILDABLE = frozenset((ROOT / "tools/tests/linux_unbuildable_tests.txt").read_text().split())
PER_SYSTEM = re.compile(r'target_os\s*=\s*"(?:linux|macos)"')


def entries(name):
    lines = (ROOT / "tools/ci" / name).read_text().splitlines()
    return [line for line in lines if line.strip() and not line.startswith("#")]


def rules():
    """Every rule a BUILD file names, as its label and its keywords."""
    for build in ROOT.rglob("BUILD.bazel"):
        package = build.parent.relative_to(ROOT).as_posix()
        for node in ast.walk(ast.parse(build.read_text())):
            if isinstance(node, ast.Call):
                words = {keyword.arg: keyword.value for keyword in node.keywords}
                name = words.get("name")
                if isinstance(name, ast.Constant):
                    yield f"//{'' if package == '.' else package}:{name.value}", node, words


def literals(node):
    return [each.value for each in ast.walk(node) if isinstance(each, ast.Constant)] if node else []


def needs_macos():
    """The tests outside the Apple apps that tell Bazel they need macOS and are not manual."""
    found = set()
    for label, call, words in rules():
        if not getattr(call.func, "id", "").endswith("_test") or label.startswith("//apple"):
            continue
        if "@platforms//os:macos" in literals(words.get("target_compatible_with")) and "manual" not in literals(words.get("tags")):
            found.add(label)
    return found


class Lists(unittest.TestCase):
    # spec: ci/linux-tests/the-tests-that-stay-off-linux-are-pinned
    def test_the_macos_list_is_what_the_build_files_say(self):
        listed = set(entries("macos_only_tests.txt"))
        self.assertEqual(sorted(needs_macos() - listed), [], "a test needs macOS and macos_only_tests.txt does not name it")
        self.assertEqual(sorted(listed - needs_macos()), [], "macos_only_tests.txt names a test that does not say it needs macOS")

    # spec: ci/linux-tests/the-tests-that-stay-off-linux-are-pinned
    def test_the_list_of_tests_that_do_not_compile_yet_only_shrinks_and_gives_reasons(self):
        rows = [line.split("\t") for line in entries("linux_unbuildable_tests.tsv")]
        self.assertEqual([row for row in rows if len(row) != 2 or not row[1].strip()], [])
        self.assertEqual(sorted({row[0] for row in rows} - UNBUILDABLE), [], "the list gained a target")

    # spec: ci/linux-tests/the-tests-that-stay-off-linux-are-pinned
    def test_no_list_names_a_target_of_a_package_that_does_not_exist(self):
        named = entries("macos_only_tests.txt") + [line.split("\t")[0] for line in entries("linux_unbuildable_tests.tsv")]
        missing = [label for label in named if not (ROOT / label.removeprefix("//").split(":")[0] / "BUILD.bazel").is_file()]
        self.assertEqual(missing, [])

    # spec: ci/linux-tests/some-tests-run-whatever-the-ledger-holds
    def test_the_guards_and_every_crate_with_code_of_its_own_per_system_always_run(self):
        always = entries("always_run.txt")
        self.assertIn("//tools:public_data_guard_test", always)
        self.assertIn("//crates/scenarios:transcript_guard_test", always)
        crates = {path.relative_to(ROOT / "crates").parts[0] for path in (ROOT / "crates").rglob("*.rs")
                  if PER_SYSTEM.search(path.read_text())}
        self.assertEqual(sorted(crate for crate in crates if f"//crates/{crate}/..." not in always), [])


if __name__ == "__main__":
    unittest.main()
