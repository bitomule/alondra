#!/usr/bin/env python3
"""The pull request workflow builds the spec validator from the pull request and stays unprivileged."""
import json
import os
from pathlib import Path
import re
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
BUILD = "python3 tools/ci/check_build.py //crates/alondra:alondra-spec"
OWN_BRANCH = "github.event_name == 'workflow_dispatch' || github.event.pull_request.head.repo.full_name == github.repository"
KEY_FOR_OWN_BRANCHES = "${{ (" + OWN_BRANCH + ") && secrets.BUILDBUDDY_API_KEY || '' }}"
KEEP_KEY = """umask 077
if [ -n "$BUILDBUDDY_API_KEY" ]; then printf '%s\\n' "$BUILDBUDDY_API_KEY" > "$RUNNER_TEMP/buildbuddy-api-key"; fi
"""
PROSE_GUARD = "python3 tools/tests/test_prose_decisions.py"
VALIDATE = ".bazel-links/bazel-bin/crates/alondra/alondra-spec validate --base HEAD^1"


def workflow_text():
    return (ROOT / ".github/workflows/ci.yml").read_text()


def quoted_list(path, key):
    """The texts of the one-line list `key` of a TOML file."""
    return re.findall(r'"([^"]+)"', re.search(rf"^{key} = \[(.*)\]$", (ROOT / path).read_text(), re.M)[1])


def spec_marks(path):
    return re.findall(r"^\s*#\s*(?:implements|spec):\s*\S+", (ROOT / path).read_text(), re.M)


def probata_pins():
    """What each workspace manifest that depends on Probata says of it, by path."""
    pins = {}
    for member in re.findall(r'"([^"]+)"', re.search(r"^members = \[(.*)\]$", (ROOT / "Cargo.toml").read_text(), re.M)[1]):
        found = re.search(r"^probata\b.*$", (ROOT / member / "Cargo.toml").read_text(), re.M)
        if found:
            pins[f"{member}/Cargo.toml"] = found[0]
    return pins


def ci_job():
    return json.loads(workflow_text())["jobs"]["CI"]


class WorkflowContract(unittest.TestCase):
    # spec: ci/pull-request-check/one-job-named-ci
    def test_one_stable_job_named_ci_is_the_only_job(self):
        workflow = json.loads(workflow_text())
        self.assertEqual(set(workflow["jobs"]), {"CI"})
        self.assertEqual(workflow["jobs"]["CI"]["name"], "CI")

    # spec: ci/pull-request-check/one-job-named-ci
    def test_only_pull_requests_or_explicit_manual_runs_can_reserve_a_runner(self):
        workflow = json.loads(workflow_text())
        self.assertEqual(workflow["on"], {"pull_request": {"branches": ["main"]}, "workflow_dispatch": {}})

    # spec: ci/changed-files/pull-request-compares-with-main
    # spec: ci/pull-request-check/builds-the-validator-from-the-pull-request
    def test_the_validator_is_built_from_the_checked_out_tree_and_run_before_the_tests(self):
        steps = ci_job()["steps"]
        self.assertEqual(steps[0]["uses"].split("@")[0], "actions/checkout")
        self.assertEqual(steps[0]["with"], {"fetch-depth": 2, "persist-credentials": False})
        for node in [ci_job(), *steps]:
            if node.get("name") != "Remove the key file":
                self.assertNotIn("if", node)
            self.assertNotIn("continue-on-error", node)
        for step in steps:
            self.assertNotIn("working-directory", step)
        self.assertNotIn("defaults", ci_job())
        self.assertNotIn("defaults", json.loads(workflow_text()))
        builds = [index for index, step in enumerate(steps) if step.get("run") == BUILD]
        self.assertEqual(len(builds), 1)
        self.assertGreater(builds[0], 0)
        runs = [step.get("run", "") for step in steps]
        [validates] = [index for index, run in enumerate(runs) if run == VALIDATE]
        [tests] = [index for index, run in enumerate(runs) if run.startswith("python3 tools/ci/pending_tests.py linux ")]
        self.assertIn("common --symlink_prefix=.bazel-links/bazel-", (ROOT / ".bazelrc").read_text().splitlines())
        self.assertLess(builds[0], validates)
        self.assertLess(validates, tests)

    def test_the_prose_decision_guard_runs_because_no_suite_of_the_ledger_covers_the_whole_tree(self):
        self.assertIn(PROSE_GUARD, [step.get("run") for step in ci_job()["steps"]])

    # spec: ci/pull-request-check/pinned-rust
    def test_the_rust_version_comes_from_the_bazel_configuration_and_not_from_the_workflow(self):
        text = workflow_text()
        self.assertNotIn("rustup", text)
        self.assertNotIn("cargo", text)
        toolchains = re.findall(r"^rust\.toolchain\(\n(.*?)^\)", (ROOT / "MODULE.bazel").read_text(), re.M | re.S)
        self.assertEqual(len(toolchains), 1)
        self.assertRegex(toolchains[0], r'(?m)^    versions = \["\d+\.\d+\.\d+"\],$')

    # spec: ci/pull-request-check/stale-module-lock-refused
    def test_ci_and_a_release_refuse_a_stale_module_lock_and_a_local_build_updates_it(self):
        lines = [line.split() for line in (ROOT / ".bazelrc").read_text().splitlines() if not line.startswith("#")]
        modes = {(words[0], word) for words in lines for word in words[1:] if word.startswith("--lockfile_mode")}
        self.assertEqual(modes, {("common:ci", "--lockfile_mode=error"), ("common:release", "--lockfile_mode=error")})

    # spec: ci/pull-request-check/version-bump-reopens-nothing
    def test_the_files_a_version_bump_changes_count_for_no_check(self):
        exempt = quoted_list("specs/ci/pull-request-check.toml", "exempt")
        for path in ("Cargo.toml", "version.bzl"):
            self.assertRegex((ROOT / path).read_text(), r'(?m)^(version|VERSION) = "\d+\.\d+\.\d+"$')
            self.assertEqual(spec_marks(path), [], path)
            self.assertIn(path, exempt)
        self.assertLessEqual({"Cargo.lock", "MODULE.bazel.lock"}, set(quoted_list("alondra.toml", "ignore")))

    # spec: ci/pull-request-check/probata-pin-reopens-what-uses-it
    def test_every_crate_that_uses_probata_pins_the_same_commit_and_answers_for_a_spec(self):
        pins = probata_pins()
        self.assertGreater(len(pins), 0)
        self.assertEqual(len(set(pins.values())), 1, pins)
        for path, pin in pins.items():
            self.assertRegex(pin, r'^probata = \{ git = "https://github\.com/bitomule/probata", rev = "[0-9a-f]{40}"', path)
            self.assertEqual(len(spec_marks(path)), 1, path)
        self.assertNotIn("probata", (ROOT / "Cargo.toml").read_text())

    # spec: ci/pull-request-check/no-musts
    def test_nothing_of_musts_is_left_in_the_workflow(self):
        self.assertNotIn("musts", workflow_text().lower())

    # spec: ci/pull-request-check/holds-no-privilege
    def test_workflow_uses_read_only_permissions_and_pinned_actions_and_publishes_nothing(self):
        text = workflow_text()
        workflow = json.loads(text)
        job = workflow["jobs"]["CI"]
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertNotIn("pull_request_target", text)
        self.assertNotIn("permissions", job)
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertIn("timeout-minutes", job)
        uses = [step for step in job["steps"] if "uses" in step]
        self.assertEqual(len(uses), 1)
        for step in uses:
            self.assertRegex(step["uses"], r"^actions/checkout@[a-f0-9]{40}$")
            self.assertIs(step["with"]["persist-credentials"], False)

    # spec: ci/pull-request-check/key-only-for-own-branches
    def test_only_a_branch_of_this_repository_or_a_manual_run_gets_the_cache_key(self):
        job = ci_job()
        self.assertEqual(job["environment"], {"name": "pull-request", "deployment": False})
        [holder] = [step for step in job["steps"] if "secrets" in json.dumps(step)]
        self.assertEqual(holder["env"], {"BUILDBUDDY_API_KEY": KEY_FOR_OWN_BRANCHES})
        self.assertEqual(holder["run"], KEEP_KEY)
        self.assertEqual(workflow_text().count("secrets"), 1)

    def test_ci_config_does_not_enable_uploads_or_buildbuddy(self):
        rc = (ROOT / ".bazelrc").read_text()
        ci_flags = [line for line in rc.splitlines() if line.startswith(("common:ci ", "build:ci ", "test:ci "))]
        self.assertIn("common:ci --remote_cache=", ci_flags)
        self.assertIn("common:ci --noremote_upload_local_results", ci_flags)
        self.assertIn("common:ci --bes_backend=", ci_flags)
        self.assertFalse(any("--config=" in line or "buildbuddy" in line for line in ci_flags))


CLIPPY_FLAGS = "--@rules_rust//rust/settings:clippy_flags="
CLIPPY_ASPECT = "--aspects=@rules_rust//rust:defs.bzl%rust_clippy_aspect"
CLIPPY_OUTPUTS = "--output_groups=+clippy_checks"


class ForbiddenMethods(unittest.TestCase):
    def setUp(self):
        self.lines = (ROOT / ".bazelrc").read_text().splitlines()

    def flags(self, command):
        return [line.split(None, 1)[1] for line in self.lines if line.startswith(command + " ")]

    # spec: ci/forbidden-methods/a-build-runs-clippy
    def test_an_ordinary_build_runs_clippy(self):
        build = self.flags("build")
        self.assertIn(CLIPPY_ASPECT, build)
        self.assertIn(CLIPPY_OUTPUTS, build)

    # spec: ci/forbidden-methods/a-test-runs-clippy
    def test_a_test_run_keeps_clippy(self):
        for line in self.lines:
            if line.startswith(("test ", "test:")):
                self.assertNotRegex(line, "--(no)?aspects|clippy|--output_groups|--config=clippy")

    # spec: ci/forbidden-methods/only-the-forbidden-methods-are-required
    def test_the_required_lint_is_the_forbidden_methods_alone(self):
        build = self.flags("build")
        self.assertEqual([flag for flag in build if flag.startswith(CLIPPY_FLAGS)],
                         [CLIPPY_FLAGS + "-Aclippy::all,-Dclippy::disallowed_methods"])
        self.assertIn("--@rules_rust//rust/settings:clippy.toml=//:clippy.toml", build)

    # spec: ci/forbidden-methods/clippy-results-are-cached
    def test_what_clippy_looked_at_may_come_from_a_cache(self):
        rules = [rule for flag in self.flags("common") if flag.startswith("--modify_execution_info=")
                 for rule in flag.split("=", 1)[1].split(",")]
        self.assertIn("^Clippy$=-no-cache", rules)
        for flag in self.flags("common") + self.flags("build"):
            self.assertNotIn("incremental=../", flag)
            self.assertNotRegex(flag, "clippy.*incremental")

    # spec: ci/forbidden-methods/the-full-lint-stays-informative
    def test_the_full_lint_is_required_nowhere(self):
        full = self.flags("build:clippy")
        self.assertTrue(any(flag.startswith(CLIPPY_FLAGS + "-Dwarnings,-Dclippy::all,") for flag in full))
        for command in ("common", "build", "test", "common:ci", "build:ci", "test:ci",
                        "common:release", "build:release"):
            self.assertNotIn("--config=clippy", self.flags(command))


if __name__ == "__main__":
    unittest.main()
