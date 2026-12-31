#!/usr/bin/env python3
# implements: ci/linux-tests
"""What the check of a pull request, a release and a beta test: the real list of tests without a pass, over
a repository and a ledger of its own, with a Bazel stood in by a script that answers its queries."""
import contextlib
import importlib.machinery
import importlib.util
import io
import os
import platform
import re
from pathlib import Path
from xml.etree import ElementTree
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
LISTER = Path(os.environ["UNPASSED_TESTS"]).resolve()
SPEC = Path(os.environ["ALONDRA_SPEC"]).resolve()
sys.path.insert(0, str(ROOT / "tools/ci"))
module = importlib.util.spec_from_file_location("pending_tests", ROOT / "tools/ci/pending_tests.py")
pending = importlib.util.module_from_spec(module)
module.loader.exec_module(pending)

TEST = "//:refund_test"
FAKE_BAZEL = f"""#!{sys.executable}
import json, os, sys
arguments = sys.argv[1:]
with open(os.environ['BAZEL_CALLS'], 'a') as log:
    log.write(json.dumps(arguments) + '\\n')
if arguments[0] == 'query':
    if '--output=label' in arguments:
        print('{TEST}')
    else:
        print('<query><rule class="sh_test" name="{TEST}" location="BUILD.bazel:1:1">'
              '<list name="srcs"><label value="//:refund_test.sh"/></list>'
              '<rule-input name="//:refund_test.sh"/><rule-input name="//:undeclared.txt"/></rule></query>')
elif arguments[0] == 'build' and '--config=pull-request' in arguments:
    sys.exit(int(os.environ.get('BAZEL_CACHED_BUILD_EXIT', '0')))
elif arguments[0] == 'test':
    code = int(os.environ.get('BAZEL_EXIT', '0'))
    for argument in arguments:
        if argument.startswith('--target_pattern_file='):
            with open(os.environ['BAZEL_TARGETS'], 'w') as out, open(argument.partition('=')[2]) as given:
                out.write(given.read())
        if argument.startswith('--build_event_json_file='):
            with open(argument.partition('=')[2], 'w') as events:
                events.write(json.dumps({{'id': {{'testSummary': {{'label': '{TEST}'}}}}, 'testSummary': {{'overallStatus': 'PASSED'}}}}) + '\\n')
                events.write(json.dumps({{'id': {{'buildFinished': {{}}}}, 'finished': {{'exitCode': {{}}}}}}) + '\\n')
    sys.exit(code)
"""
FEATURE = """Feature: Billing
  Money given back.

  Scenario: Refund what is left
    Given a paid order
    When it is refunded
    Then the customer gets what is left
"""


class PendingTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.repo, self.origin = self.folder / "repo", self.folder / "origin.git"
        self.calls, self.targets = self.folder / "calls", self.folder / "targets"
        bin = self.folder / "bin"
        bin.mkdir()
        (bin / "bazelisk").write_text(FAKE_BAZEL)
        (bin / "bazelisk").chmod(0o755)
        environment = patch.dict(os.environ, {
            "PATH": f"{bin}{os.pathsep}/usr/bin{os.pathsep}/bin", "HOME": str(self.folder), "GIT_CONFIG_NOSYSTEM": "1",
            "BAZEL_CALLS": str(self.calls), "BAZEL_TARGETS": str(self.targets), "BAZEL_EXIT": "0"})
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop("BUILDBUDDY_API_KEY_FILE", None)
        lists = {"macos_only_tests.txt": ["//mac:only_test"], "linux_unbuildable_tests.tsv": ["//later:test"], "always_run.txt": []}
        self.lists = lists
        for name, value in {"LISTER_PATH": str(LISTER), "entries": lambda name: lists[name]}.items():
            stand_in = patch.object(pending, name, value)
            stand_in.start()
            self.addCleanup(stand_in.stop)
        self.make_repository()
        previous = os.getcwd()
        os.chdir(self.repo)
        self.addCleanup(os.chdir, previous)

    def git(self, *arguments, at=None):
        subprocess.run(("git", "-C", str(at or self.repo), *arguments), check=True, capture_output=True)

    def write(self, path, text):
        (self.repo / path).parent.mkdir(parents=True, exist_ok=True)
        (self.repo / path).write_text(text)

    def make_repository(self):
        subprocess.run(("git", "init", "-q", "--bare", str(self.origin)), check=True)
        subprocess.run(("git", "init", "-q", "-b", "main", str(self.repo)), check=True)
        self.write("alondra.toml", "format = 1\n\n[specs]\nenabled = true\nengine = 'probata'\n")
        self.write("specs/probata.toml", "[runner.bazel]\n")
        self.write("specs/billing/billing.feature", FEATURE)
        self.write("BUILD.bazel", "")
        self.write("refund_test.sh", "# spec: billing/refund-what-is-left\n")
        self.write("undeclared.txt", "one\n")
        for name in ("extension.json", "probata-bazel"):
            self.write(f"extensions/bazel/{name}", (ROOT / "extensions/bazel" / name).read_text())
        (self.repo / "extensions/bazel/probata-bazel").chmod(0o755)
        self.write(".gitignore", ".probata/\n")
        for arguments in (("config", "user.email", "ana@example.com"), ("config", "user.name", "Ana"),
                          ("config", "commit.gpgsign", "false"), ("remote", "add", "origin", str(self.origin)),
                          ("add", "-A"), ("commit", "-qm", "base"), ("push", "-q", "origin", "main")):
            self.git(*arguments)
        self.start_an_empty_ledger()

    def start_an_empty_ledger(self):
        empty = subprocess.run(("git", "-C", str(self.repo), "hash-object", "-t", "tree", "-w", "--stdin"),
                               input="", check=True, capture_output=True, text=True).stdout.strip()
        commit = subprocess.run(("git", "-C", str(self.repo), "commit-tree", empty, "-m", "ledger"),
                                check=True, capture_output=True, text=True).stdout.strip()
        self.git("push", "-q", "origin", f"{commit}:refs/probata/ledger")

    def record_a_pass(self):
        subprocess.run((str(SPEC), "run"), check=True, capture_output=True)
        self.calls.write_text("")

    def run_step(self, platform="linux"):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = pending.main(platform, ["--config=ci"])
        return code, output.getvalue()

    def tested(self):
        return self.targets.read_text().split() if self.targets.exists() else []

    # spec: ci/linux-tests/a-test-nobody-passed-runs-and-its-failure-fails-the-check
    def test_a_test_nobody_passed_runs_and_its_failure_is_the_steps(self):
        os.environ["BAZEL_EXIT"] = "3"
        code, output = self.run_step()
        self.assertEqual(code, 3, output)
        self.assertIn(TEST, self.tested())
        self.assertIn(TEST, output)

    # spec: ci/linux-tests/a-test-passed-with-the-same-code-does-not-run
    def test_a_test_passed_with_this_code_does_not_run(self):
        self.record_a_pass()
        code, output = self.run_step()
        self.assertEqual(code, 0, output)
        self.assertNotIn(TEST, self.tested())

    # spec: ci/linux-tests/a-dependency-that-changed-makes-the-test-run-again
    def test_a_dependency_no_rule_declares_makes_it_run_again(self):
        self.record_a_pass()
        self.write("undeclared.txt", "two\n")
        code, output = self.run_step()
        self.assertEqual(code, 0, output)
        self.assertIn(TEST, self.tested())

    # spec: ci/linux-tests/a-pass-recorded-on-a-mac-counts-on-linux
    def test_a_fingerprint_is_the_same_on_a_mac_and_on_linux(self):
        path = str(ROOT / "extensions/bazel/probata-bazel")
        loader = importlib.machinery.SourceFileLoader("probata_bazel", path)
        extension = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
        loader.exec_module(extension)
        root = ElementTree.fromstring(f'<query><rule class="sh_test" name="{TEST}" location="BUILD.bazel:1:1">'
                                      '<rule-input name="//:refund_test.sh"/></rule></query>')
        found = []
        for name, system in (("darwin", "Darwin"), ("linux", "Linux")):
            with patch.object(sys, "platform", name), patch.object(platform, "system", lambda: system):
                found.append(extension.fingerprints(root, [TEST], []))
        self.assertEqual(found[0], found[1])

    # spec: ci/linux-tests/a-test-tagged-manual-never-runs
    # spec: ci/mac-tests-before-publishing/a-mac-test-tagged-manual-never-runs-before-publishing
    def test_neither_platform_asks_for_a_test_tagged_manual(self):
        for name in ("linux", "mac"):
            self.assertRegex(pending.expression(name), "except .*" + re.escape(pending.MANUAL))
        pattern = pending.MANUAL.split('"')[1]
        for tags in ("[manual]", "[exclusive, manual]", "[manual, local]"):
            self.assertRegex(tags, pattern)
        self.assertNotRegex("[manual-run]", pattern)

    # spec: ci/linux-tests/nothing-left-to-run-passes-without-testing
    def test_nothing_left_tests_nothing(self):
        self.record_a_pass()
        code, output = self.run_step("mac")
        self.assertEqual(code, 0, output)
        self.assertNotIn('"test"', self.calls.read_text())

    # spec: ci/linux-tests/a-check-that-cannot-tell-what-was-passed-fails
    # spec: ci/mac-tests-before-publishing/without-knowing-what-was-passed-nothing-is-published
    def test_without_the_ledger_or_the_list_nothing_counts_as_passed(self):
        self.record_a_pass()
        self.git("remote", "set-url", "origin", str(self.folder / "gone.git"))
        self.assertEqual(self.run_step()[0], 2)
        self.git("remote", "set-url", "origin", str(self.origin))
        self.write("specs/billing/billing.feature", "Feature: Billing\n\n  Scenario: Broken\n    When x\n")
        self.assertEqual(self.run_step()[0], 2)
        self.assertEqual(self.tested(), [])

    # spec: ci/linux-tests/some-tests-run-whatever-the-ledger-holds
    def test_what_always_runs_is_tested_with_a_pass_on_record(self):
        self.record_a_pass()
        self.lists["always_run.txt"] = [TEST]
        code, output = self.run_step()
        self.assertEqual(code, 0, output)
        self.assertIn(TEST, self.tested())
        self.assertIn("-//later:test", self.tested())

    # spec: ci/mac-tests-before-publishing/only-the-mac-tests-without-a-pass-run
    def test_a_mac_asks_for_the_apps_and_the_macos_tests_alone(self):
        self.lists["always_run.txt"] = ["//tools:public_data_guard_test"]
        code, output = self.run_step("mac")
        self.assertEqual(code, 0, output)
        self.assertEqual(self.tested(), [TEST])
        self.assertIn("//apple/... + set(//mac:only_test)", pending.expression("mac"))

    # spec: ci/linux-tests/the-check-keeps-no-privilege-to-run-the-tests
    def test_with_the_key_the_tests_read_the_cache_as_a_pull_request_and_without_it_alone(self):
        key = self.folder / "key"
        for content, cached in (("AbC123\n", True), ("", False)):
            key.write_text(content)
            self.calls.write_text("")
            with patch.dict(os.environ, {"BUILDBUDDY_API_KEY_FILE": str(key), "COMMIT_SHA": "0" * 40}):
                self.assertEqual(self.run_step()[0], 0)
            self.assertEqual("--config=pull-request" in self.calls.read_text(), cached)

    # spec: ci/buildbuddy/tests-survive-buildbuddy
    def test_a_lister_buildbuddy_fails_to_build_is_built_and_tested_without_it(self):
        key = self.folder / "key"
        key.write_text("AbC123\n")
        with patch.dict(os.environ, {"BUILDBUDDY_API_KEY_FILE": str(key), "COMMIT_SHA": "0" * 40, "BAZEL_CACHED_BUILD_EXIT": "39"}):
            code, output = self.run_step()
        self.assertEqual(code, 0, output)
        self.assertIn(TEST, self.tested())


if __name__ == "__main__":
    unittest.main()
