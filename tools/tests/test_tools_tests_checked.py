#!/usr/bin/env python3
"""The tests //... leaves out are the ones listed beside this test, and the rest owner runs the rest."""
import os
from pathlib import Path
import re
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
MAPPINGS = ROOT / "tools/tests/real_host_cases"
REMOVED_TARGETS = {
    "//crates/engine-sdk:engine_sdk_host_test",
    "//crates/daemon-server:daemon_server_host_test",
    "//crates/alondrad:codex_adoption_process_test",
}
SOURCES = (".rs", ".mjs", ".ts")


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


def rows():
    found = []
    for mapping in sorted(MAPPINGS.glob("*.tsv")):
        for line in mapping.read_text().splitlines():
            if line.strip():
                found.append((mapping.name, *line.split("\t")))
    return found


def package_of(target):
    return target.removeprefix("//").split(":")[0]


def test_name(name):
    return name.rsplit("::", 1)[-1].split(": ", 1)[-1]


def runs_in(target, name):
    wanted = test_name(name)
    spelled = [wanted, wanted.replace(" ", "_")]
    for source in (ROOT / package_of(target)).rglob("*"):
        if source.suffix in SOURCES and "node_modules" not in source.parts:
            text = source.read_text()
            if any(f"fn {spelling}(" in text or f"'{spelling}'" in text or f"console.log('{spelling}')" in text for spelling in spelled):
                return True
    return False


def rust_sources():
    for source in (ROOT / "crates").rglob("*.rs"):
        if "node_modules" not in source.parts:
            yield source.relative_to(ROOT).as_posix(), source.read_text()


class ManualTests(unittest.TestCase):
    # spec: legacy.all-tests/manual-tests-are-listed
    def test_the_tests_tagged_manual_are_the_listed_ones(self):
        tagged = targets(Path(os.environ["MANUAL_TESTS"]).read_text())
        listed = targets(Path(os.environ["MANUAL_TESTS_LIST"]).read_text())
        self.assertEqual(differences(tagged, listed), [])
        self.assertEqual(
            listed,
            [
                "//agent-host:codex_native_cells_test",
                "//agent-host:codex_native_test",
                "//bazel/incremental/tests:test_fixture",
                "//tests/native/claude:accounts_test",
                "//tests/native/claude:mcp_sign_in_test",
                "//tests/native/claude:text_roundtrip_test",
            ],
        )

    # spec: legacy.all-tests/a-new-manual-test-is-reported
    def test_a_test_tagged_manual_that_the_list_does_not_name_is_reported(self):
        self.assertEqual(differences(["//tools:example_test"], []), ['//tools:example_test is tagged "manual" and missing from the list'])

    # spec: legacy.all-tests/a-listed-test-that-runs-is-reported
    def test_a_listed_test_that_is_no_longer_tagged_manual_is_reported(self):
        self.assertEqual(differences([], ["//tools:example_test"]), ['//tools:example_test is listed but not tagged "manual"'])


class OptInSuite(unittest.TestCase):
    # spec: legacy.all-tests/opt-in-suite-runs-the-list
    def test_the_suite_opt_in_runs_the_listed_tests_in_order(self):
        suite = boundary_of_legacy().split("[[suite]]")[2]
        listed = [line.strip() for line in (ROOT / "tools/tests/manual_tests.txt").read_text().splitlines() if line.strip() and not line.startswith("#")]
        self.assertIn('id = "opt-in"', suite)
        self.assertEqual(strings(re.search(r"^run = \[(.*?)^\]", suite, re.MULTILINE | re.DOTALL).group(1)), ["bazelisk", "test", *listed])


class NoRealHostTest(unittest.TestCase):
    # spec: legacy.all-tests/no-real-host-test-is-left
    def test_no_test_starts_a_real_host_or_a_real_daemon(self):
        tests = targets(Path(os.environ["ALL_TESTS"]).read_text())
        removed = {
            "//crates/engine-sdk:engine_sdk_host_test",
            "//crates/alondrad:codex_adoption_process_test",
            "//apple/Mermaid:AlondraMermaidSignposts",
        }
        self.assertEqual(sorted(removed & set(tests)), [])
        self.assertEqual([target for target in tests if target.startswith("//tests/sandbox:")], [])

    # spec: legacy.all-tests/no-real-host-test-is-left
    def test_the_release_names_no_test_of_its_own(self):
        release = (ROOT / "deploy/brew/local-release.py").read_text()
        self.assertNotIn("RELEASE_ONLY_TESTS", release)
        tested = re.search(r"bazel\('test', (.*)\)", release).group(1)
        self.assertEqual([target for target in strings(tested) if not target.startswith(("//crates/", "//deploy/brew/"))], [])

    # spec: legacy.all-tests/sandbox-journeys-are-tools
    def test_the_sandbox_journeys_are_executables_started_with_bazelisk_run(self):
        build = (ROOT / "tests/sandbox/BUILD.bazel").read_text()
        names = re.findall(r'sh_binary\(\s*name = "(\w+)"', build)
        self.assertEqual(sorted(names), ["allow_always", "demo_world", "doc_review", "journeys", "scenarios", "sdk_journey", "seed"])
        self.assertNotIn("sh_test", build)
        for path in ["Makefile", "docs/running-tests.md", "tools/sandbox/README.md"]:
            self.assertNotIn("bazelisk test //tests/sandbox", (ROOT / path).read_text(), path)


class HostContract(unittest.TestCase):
    # spec: legacy.host-contract/contract-runs-on-every-change
    def test_the_contract_of_the_three_hosts_runs_real_and_fake_in_the_whole_repository(self):
        tests = {line.strip() for line in Path(os.environ["ALL_TESTS"]).read_text().splitlines() if line.strip()}
        manual = {line.strip() for line in Path(os.environ["MANUAL_TESTS"]).read_text().splitlines() if line.strip()}
        contract = {
            "//crates/provider-claude:sdk_worker_test",
            "//crates/provider-claude:claude_host_model_test",
            "//crates/provider-codex:codex_host_test",
            "//crates/provider-codex:provider_codex_test",
            "//crates/provider-antigravity:antigravity_host_test",
            "//crates/provider-antigravity:provider_antigravity_test",
        }
        self.assertEqual(sorted(contract - tests), [])
        self.assertEqual(sorted(contract & manual), [])

    # spec: legacy.host-contract/tests-use-the-faithful-fakes
    def test_only_the_models_the_contract_checks_play_a_claude_codex_or_antigravity_host(self):
        models = {"ClaudeModel": "crates/provider-claude/model/", "CodexModel": "crates/provider-codex/model/", "AntigravityModel": "crates/provider-antigravity/model/"}
        strangers = []
        for path, text in rust_sources():
            for kind in re.findall(r"impl (?:[\w:]+::)?Serve for (\w+)", text):
                if kind in models and not path.startswith(models[kind]):
                    strangers.append(f"{path}: {kind} is served outside {models[kind]}")
                if kind not in models and kind not in {"Models", "OrchestratorModel", "Silent", "Answering", "Stubborn"}:
                    strangers.append(f"{path}: {kind} serves a host the contract does not check")
        self.assertEqual(strangers, [])
        claude_contract = (ROOT / "crates/provider-claude/src/host_contract/claude_tests.rs").read_text()
        self.assertIn("Batches::new()", claude_contract, "the contract does not drive the orchestrator's Claude host")
        self.assertIn("super::launch(", claude_contract, "the contract does not drive the Claude host the daemon's tests start")
        for path in ["crates/engine-orchestrator/src/domain_orchestrator/tests/model.rs", "crates/engine-sdk/src/model_fixture/launch_fixture.rs"]:
            text = (ROOT / path).read_text()
            self.assertTrue(any(crate in text for crate in ["alondra_claude_host_model", "alondra_codex_host_model"]), path)


class NoCaseLost(unittest.TestCase):
    # spec: legacy.host-contract/no-case-lost
    def test_every_case_of_the_removed_targets_has_its_twin_in_a_target_of_the_whole_repository(self):
        tests = {line.strip() for line in Path(os.environ["ALL_TESTS"]).read_text().splitlines() if line.strip()}
        problems = []
        for mapping, old_target, old_name, new_target, new_name in rows():
            if old_target not in REMOVED_TARGETS:
                problems.append(f"{mapping}: {old_target} is not one of the removed targets")
            if new_target not in tests:
                problems.append(f"{mapping}: {new_target} is not a test of the repository")
            if not runs_in(new_target, new_name):
                problems.append(f"{mapping}: {new_name!r} is not in the sources of {new_target}")
        self.assertEqual(problems, [])

    # spec: legacy.host-contract/no-case-lost
    def test_the_removed_targets_are_no_test_of_the_repository(self):
        tests = {line.strip() for line in Path(os.environ["ALL_TESTS"]).read_text().splitlines() if line.strip()}
        self.assertEqual(sorted(REMOVED_TARGETS & tests), [])

    # spec: legacy.host-contract/no-case-lost
    def test_each_old_case_is_listed_once(self):
        old = [(target, name) for _, target, name, _, _ in rows()]
        self.assertEqual(len(old), len(set(old)))
        self.assertGreater(len(old), 0)


class TheRest(unittest.TestCase):
    # spec: legacy.all-tests/runs-every-test
    def test_the_suite_is_bazelisk_test_of_the_whole_repository(self):
        suite = boundary_of_legacy().split("[[suite]]")[1]
        self.assertEqual(strings(re.search(r"^run = \[(.*)\]$", suite, re.MULTILINE).group(1)), ["bazelisk", "test", "//..."])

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
