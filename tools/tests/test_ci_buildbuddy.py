#!/usr/bin/env python3
# implements: ci/buildbuddy
"""How GitHub Actions uses BuildBuddy: the build of the check with and without a key, what the
configurations of .bazelrc allow, and what the workflows give Bazel."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
TARGET = "//crates/alondra:alondra-spec"
COMMIT = "0123456789abcdef0123456789abcdef01234567"
ALONE = ("bazelisk", "build", "--config=ci", TARGET)
WITH_BUILDBUDDY = ("bazelisk", "build", "--config=ci", "--config=pull-request", f"--build_metadata=COMMIT_SHA={COMMIT}", TARGET)
SHUTDOWN = ("bazelisk", "shutdown")
HELPER = "--credential_helper=remote.buildbuddy.io=%workspace%/tools/buildbuddy-credential-helper.sh"
WORKFLOWS = ("ci.yml", "release.yml", "warm-remote-cache.yml")

spec = importlib.util.spec_from_file_location("check_build", ROOT / "tools/ci/check_build.py")
check_build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_build)


def jobs(workflow):
    lines = (ROOT / ".github/workflows" / workflow).read_text().splitlines()
    return json.loads("\n".join(line for line in lines if not line.startswith("#")))["jobs"]


def rc_lines():
    return [line.split(None, 1) for line in (ROOT / ".bazelrc").read_text().splitlines() if re.match(r"[a-z]", line)]


def configuration(name):
    """The options of a configuration in order, with those of every configuration it names."""
    options = []
    for command, option in rc_lines():
        if command.partition(":")[2] == name:
            nested = option.removeprefix("--config=")
            options += configuration(nested) if nested != option else [option]
    return options


def bazel_commands(job):
    """The arguments of each Bazel command a job runs, with the variables of its step."""
    for step in job["steps"]:
        for line in step.get("run", "").replace("\\\n", " ").splitlines():
            if line.startswith("bazelisk "):
                yield shlex.split(line)[1:], step.get("env", {})


class CheckBuild(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.key = Path(directory.name) / "key"
        self.calls = []

    def build(self, *codes, key="AbC123xyz\n"):
        """Runs the build of the check with a bazelisk whose builds exit with `codes`, in order."""
        if key is not None:
            self.key.write_text(key)
        self.calls.clear()
        remaining = list(codes)

        def run(arguments):
            self.calls.append(tuple(arguments))
            return subprocess.CompletedProcess(arguments, 1 if arguments[1] == "shutdown" else remaining.pop(0))

        self.output = io.StringIO()
        with patch.object(subprocess, "run", run), contextlib.redirect_stdout(self.output), \
             patch.dict(os.environ, {"BUILDBUDDY_API_KEY_FILE": str(self.key), "COMMIT_SHA": COMMIT}):
            return check_build.build([TARGET])

    # spec: ci/buildbuddy/check-with-key
    def test_with_the_key_it_reads_the_cache_and_reports(self):
        self.assertEqual(self.build(0), 0)
        self.assertEqual(self.calls, [WITH_BUILDBUDDY, SHUTDOWN])

    # spec: ci/buildbuddy/check-with-key
    def test_the_job_removes_the_key_whatever_happened_before(self):
        last = jobs("ci.yml")["CI"]["steps"][-1]
        self.assertEqual((last["if"], last["run"]), ("always()", 'rm -f "$RUNNER_TEMP/buildbuddy-api-key"'))

    # spec: ci/buildbuddy/check-without-key
    def test_without_the_key_it_builds_as_it_always_did(self):
        for key in (None, ""):
            for code in (0, 1, 34):
                with self.subTest(key=key, code=code):
                    self.assertEqual(self.build(code, key=key), code)
                    self.assertEqual(self.calls, [ALONE])

    # spec: ci/buildbuddy/check-survives-buildbuddy
    def test_what_buildbuddy_fails_is_built_without_it(self):
        for code in (32, 34, 38, 39, 45):
            for second in (0, 1):
                with self.subTest(code=code, second=second):
                    self.assertEqual(self.build(code, second), second)
                    self.assertEqual(self.calls, [WITH_BUILDBUDDY, SHUTDOWN, ALONE])
                    self.assertIn(f"BuildBuddy failed (exit {code}): building without it", self.output.getvalue())

    # spec: ci/buildbuddy/check-keeps-a-real-failure
    def test_a_build_that_does_not_compile_is_not_tried_again(self):
        self.assertEqual(self.build(1), 1)
        self.assertEqual([call for call in self.calls if "build" in call], [WITH_BUILDBUDDY])


class Configurations(unittest.TestCase):
    # spec: ci/buildbuddy/report-never-fails
    def test_a_report_is_sent_in_the_background_and_uploads_no_file(self):
        report = configuration("report")
        for option in ("--bes_backend=grpcs://remote.buildbuddy.io", "--bes_upload_mode=fully_async", "--bes_timeout=60s",
                       "--experimental_build_event_upload_strategy=local"):
            self.assertEqual([other for other in report if other.partition("=")[0] == option.partition("=")[0]], [option])

    # spec: ci/buildbuddy/no-build-waits-for-its-report-to-be-sent
    def test_no_build_waits_for_its_report_and_a_clone_sends_none(self):
        always = [option for command, option in rc_lines() if ":" not in command]
        self.assertEqual([option for option in always if option.startswith("--bes_")], ["--bes_upload_mode=fully_async"])
        self.assertIn(["common", "--bes_upload_mode=fully_async"], rc_lines())

    # spec: ci/buildbuddy/report-names-the-build
    def test_a_report_says_it_comes_from_ci_and_from_which_repository(self):
        metadata = [option.partition("=")[2] for option in configuration("report") if option.startswith("--build_metadata=")]
        self.assertEqual(sorted(metadata), ["DISABLE_COMMIT_STATUS_REPORTING=true",
                                            "REPO_URL=https://github.com/bitomule/alondra", "ROLE=CI"])
        backends = {(command, option) for command, option in rc_lines() if option.startswith("--bes_backend")}
        self.assertEqual(backends, {("common:ci", "--bes_backend="), ("common:report", "--bes_backend=grpcs://remote.buildbuddy.io")})

    # spec: ci/buildbuddy/pull-request-never-writes
    def test_a_pull_request_reads_the_cache_and_cannot_write_to_it(self):
        options = configuration("pull-request")
        self.assertIn("--remote_cache=grpcs://remote.buildbuddy.io", options)
        self.assertIn(["common:pull-request", "--config=report"], rc_lines())
        uploads = [option for option in options if "remote_upload_local_results" in option]
        self.assertEqual(uploads[-1], "--noremote_upload_local_results")

    # spec: ci/buildbuddy/key-is-never-an-option
    def test_the_key_comes_from_the_credential_helper_and_never_from_an_option(self):
        self.assertNotRegex((ROOT / ".bazelrc").read_text(), r"--(remote|remote_cache|bes)_header")
        for name in ("pull-request", "warming"):
            self.assertIn(HELPER, configuration(name))


class Workflows(unittest.TestCase):
    # spec: ci/buildbuddy/key-is-never-an-option
    def test_no_workflow_gives_bazel_the_key_in_an_option_or_a_variable(self):
        for workflow in WORKFLOWS:
            self.assertNotRegex((ROOT / ".github/workflows" / workflow).read_text(), r"--(remote|remote_cache|bes)_header")
            for name, job in jobs(workflow).items():
                self.assertNotIn("BUILDBUDDY_API_KEY", job.get("env", {}))
                for arguments, variables in bazel_commands(job):
                    self.assertNotIn("BUILDBUDDY_API_KEY", variables, (name, arguments))
        [build] = [step for step in jobs("ci.yml")["CI"]["steps"] if "check_build.py" in step.get("run", "")]
        self.assertEqual(set(build["env"]), {"BUILDBUDDY_API_KEY_FILE", "COMMIT_SHA"})

    # spec: ci/buildbuddy/main-fills-the-linux-cache
    def test_main_builds_on_linux_what_the_check_builds(self):
        linux, check = jobs("warm-remote-cache.yml")["linux"], jobs("ci.yml")["CI"]
        self.assertEqual((linux["runs-on"], linux["environment"]), (check["runs-on"], "cache-warm"))
        [build] = [arguments for arguments, _ in bazel_commands(linux) if arguments[0] == "build"]
        self.assertEqual(build, ["build", "--config=ci", "--config=warming", "--config=report",
                                 "--build_metadata=COMMIT_SHA=$GITHUB_SHA", TARGET])
        self.assertIn(f"python3 tools/ci/check_build.py {TARGET}", [step.get("run") for step in check["steps"]])

    # spec: ci/linux-tests/main-fills-the-cache-with-the-linux-results
    def test_main_runs_on_linux_the_tests_without_a_pass_and_uploads_their_results(self):
        linux = jobs("warm-remote-cache.yml")["linux"]
        self.assertEqual(linux["runs-on"].split("-")[0], "ubuntu")
        [tests] = [step for step in linux["steps"] if "pending_tests.py" in step.get("run", "")]
        options = shlex.split(tests["run"])
        self.assertEqual(options[:3], ["python3", "tools/ci/pending_tests.py", "linux"])
        self.assertIn("--config=warming", options)
        self.assertNotIn("--noremote_upload_local_results", options)
        self.assertIn("BUILDBUDDY_API_KEY_FILE", tests["env"])
        for step in linux["steps"]:
            self.assertNotRegex(step.get("run", ""), r"git push|spec run|refs/probata")

    # spec: ci/buildbuddy/main-reports
    def test_main_reports_every_build_and_test_and_waits_for_the_report(self):
        for name, job in jobs("warm-remote-cache.yml").items():
            commands = [arguments for arguments, _ in bazel_commands(job)]
            reported = [arguments for arguments in commands if arguments[0] in ("build", "test")]
            self.assertTrue(reported)
            for arguments in reported:
                self.assertIn("--config=report", arguments, name)
                self.assertIn("--build_metadata=COMMIT_SHA=$GITHUB_SHA", arguments, name)
            self.assertEqual(commands[-1][0], "shutdown", name)


if __name__ == "__main__":
    unittest.main()
