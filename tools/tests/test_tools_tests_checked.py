#!/usr/bin/env python3
"""The tests //... leaves out are the ones listed beside this test."""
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
SCRIPT_TESTS = {
    "//agent-host:antigravity_session_test": "agent-host/antigravity-session.test.mjs",
    "//agent-host:codex_session_test": "agent-host/codex-session.test.mjs",
    "//agent-host:persistent_main_test": "agent-host/persistent-main.test.mjs",
}
SERVED_ONLY_IN = {
    "ClaudeModel": ["crates/provider-claude/model/fake_claude_host.rs"],
    "CodexModel": ["crates/provider-codex/model/fake_codex_host.rs"],
    "AntigravityModel": ["crates/provider-antigravity/model/fake_antigravity_host.rs"],
    "OrchestratorModel": ["crates/provider-claude/model/fake_orchestrator.rs"],
    "Models": [
        "crates/engine-sdk/src/model_fixture/launch_fixture.rs",
        "crates/engine-orchestrator/src/domain_orchestrator/tests/model.rs",
    ],
    "Silent": ["crates/engine-doubles/src/agent_host.rs"],
    "Answering": ["crates/engine-doubles/src/agent_host.rs"],
    "Stubborn": ["crates/engine-doubles/src/agent_host.rs"],
    "Heard": ["crates/engine-doubles/src/agent_host.rs"],
}


def targets(text):
    return sorted(line.strip() for line in text.splitlines() if line.strip() and not line.startswith("#"))


def differences(tagged, listed):
    problems = [f'{target} is tagged "manual" and missing from the list' for target in sorted(set(tagged) - set(listed))]
    problems += [f'{target} is listed but not tagged "manual"' for target in sorted(set(listed) - set(tagged))]
    return problems


def strings(text):
    return re.findall(r'"([^"]*)"', text)


def quoted(text):
    return re.findall(r"""["']([^"']*)["']""", text)


def code_of(text):
    return "\n".join(line for line in text.splitlines() if not line.strip().startswith(("//", "#")))


def rows():
    found = []
    for mapping in sorted(MAPPINGS.glob("*.tsv")):
        for line in mapping.read_text().splitlines():
            if line.strip() and not line.startswith("#"):
                found.append((mapping.name, *line.split("\t")))
    return found


def package_of(target):
    return target.removeprefix("//").split(":")[0]


def test_name(name):
    return name.rsplit("::", 1)[-1].split(": ", 1)[-1]


def path_of(label):
    package, _, name = label.removeprefix("//").partition(":")
    return ROOT / package / name


def with_imports(entry):
    found, pending = set(), [entry]
    while pending:
        source = pending.pop()
        if source not in found:
            found.add(source)
            imported = re.findall(r"""^import (?:[^'"]* from )?['"](\./[^'"]+\.mjs)['"]""", source.read_text(), re.MULTILINE)
            pending += [source.parent / name for name in imported]
    return sorted(found)


def sources_of(target):
    if target in SCRIPT_TESTS:
        return with_imports(ROOT / SCRIPT_TESTS[target])
    listed = [line.strip() for line in Path(os.environ["CASE_SOURCES"]).read_text().splitlines() if line.strip()]
    owned = {label for label in listed if label.startswith(f"//{package_of(target)}:")}
    return [path_of(label) for label in sorted(owned) if path_of(label).suffix in SOURCES]


def holders(target, name):
    wanted = test_name(name)
    spelled = [wanted, wanted.replace(" ", "_")]
    found = []
    for source in sources_of(target):
        text = source.read_text()
        if any(f"fn {spelling}(" in text or f"'{spelling}'" in text or f"console.log('{spelling}')" in text for spelling in spelled):
            found.append(source)
    return found


def says_it_implements(source, rule):
    return re.search(rf"^(?://|#) implements: {re.escape(rule)}$", source.read_text(), re.MULTILINE) is not None


def rust_sources():
    for source in (ROOT / "crates").rglob("*.rs"):
        if "node_modules" not in source.parts:
            yield source.relative_to(ROOT).as_posix(), source.read_text()


class ManualTests(unittest.TestCase):
    # spec: manual-tests/manual-tests/manual-tests-are-listed [unit]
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
                "//crates/views:views_budget_test",
                "//tests/native/claude:accounts_test",
                "//tests/native/claude:mcp_sign_in_test",
                "//tests/native/claude:text_roundtrip_test",
                "//tests/native/codex:permissions_test",
            ],
        )

    # spec: manual-tests/manual-tests/a-new-manual-test-is-reported [unit]
    def test_a_test_tagged_manual_that_the_list_does_not_name_is_reported(self):
        self.assertEqual(differences(["//tools:example_test"], []), ['//tools:example_test is tagged "manual" and missing from the list'])

    # spec: manual-tests/manual-tests/a-listed-test-that-runs-is-reported [unit]
    def test_a_listed_test_that_is_no_longer_tagged_manual_is_reported(self):
        self.assertEqual(differences([], ["//tools:example_test"]), ['//tools:example_test is listed but not tagged "manual"'])


class NoRealHostTest(unittest.TestCase):
    def test_no_test_starts_a_real_host_or_a_real_daemon(self):
        tests = targets(Path(os.environ["ALL_TESTS"]).read_text())
        removed = {
            "//crates/engine-sdk:engine_sdk_host_test",
            "//crates/alondrad:codex_adoption_process_test",
            "//apple/Mermaid:AlondraMermaidSignposts",
        }
        self.assertEqual(sorted(removed & set(tests)), [])

    # spec: fake-hosts/real-hosts/the-tests-on-real-hosts-do-not-come-back [unit]
    def test_the_release_names_no_test_of_its_own(self):
        release = (ROOT / "deploy/brew/local-release.py").read_text()
        self.assertNotIn("RELEASE_ONLY_TESTS", release)
        calls = re.findall(r"bazel\('test'(.*)\)", release)
        self.assertGreater(len(calls), 0)
        constants = dict(re.findall(r"^(\w+) = '([^']*)'", release, re.M))
        arguments = [argument.strip() for call in calls for argument in call.split(",") if argument.strip()]
        values = [constants.get(argument, argument.strip("'\"")) for argument in arguments]
        self.assertEqual(sorted({value for value in values if value.startswith("//")}), ["//deploy/brew/...", "//tools:test_wrapper_test"])

    # spec: fake-hosts/real-hosts/the-sandbox-journeys-are-tools [unit]
    def test_the_sandbox_journeys_are_executables_started_with_bazelisk_run(self):
        build = (ROOT / "tests/sandbox/BUILD.bazel").read_text()
        names = re.findall(r'sh_binary\(\s*name = "(\w+)"', build)
        self.assertEqual(sorted(names), ["allow_always", "demo_world", "doc_review", "journeys", "scenarios", "sdk_journey", "seed"])
        self.assertNotIn("sh_test", build)
        tests = targets(Path(os.environ["ALL_TESTS"]).read_text())
        self.assertEqual([target for target in tests if target.startswith("//tests/sandbox:")], [])
        started = {}
        for path in ["Makefile", "docs/running-tests.md", "tools/sandbox/README.md"]:
            started[path] = set(re.findall(r"bazelisk (\w+) //tests/sandbox:", (ROOT / path).read_text()))
        self.assertEqual(started, {"Makefile": set(), "docs/running-tests.md": {"run"}, "tools/sandbox/README.md": {"run"}})


class HostContract(unittest.TestCase):
    # spec: fake-hosts/contract/the-contract-runs-on-every-change [unit]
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

    # spec: fake-hosts/contract/every-fake-host-the-tests-start-is-one-the-contract-checks [unit]
    def test_only_the_models_the_contract_checks_play_a_claude_codex_or_antigravity_host(self):
        served = {}
        for path, text in rust_sources():
            for kind in re.findall(r"impl (?:[\w:]+::)?Serve for (\w+)", code_of(text)):
                served.setdefault(kind, []).append(path)
        self.assertEqual({kind: sorted(paths) for kind, paths in served.items()}, {kind: sorted(paths) for kind, paths in SERVED_ONLY_IN.items()})

    # spec: fake-hosts/contract/every-fake-host-the-tests-start-is-one-the-contract-checks [unit]
    def test_the_contract_drives_both_fake_claude_hosts_and_the_fixtures_delegate_to_the_checked_models(self):
        claude_contract = code_of((ROOT / "crates/provider-claude/src/host_contract/claude_tests.rs").read_text())
        self.assertIn("Batches::new()", claude_contract, "the contract does not drive the orchestrator's Claude host")
        self.assertIn("super::launch(", claude_contract, "the contract does not drive the Claude host the daemon's tests start")
        for path in ["crates/engine-orchestrator/src/domain_orchestrator/tests/model.rs", "crates/engine-sdk/src/model_fixture/launch_fixture.rs"]:
            text = code_of((ROOT / path).read_text())
            self.assertRegex(text, r"alondra_codex_host_model::plays\(", path)
            self.assertRegex(text, r"self\.codex\.connect\(", path)
            self.assertRegex(text, r"self\.claude\.connect\(", path)


class NoCaseLost(unittest.TestCase):
    # spec: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost [unit]
    def test_every_case_of_the_removed_targets_has_its_twin_in_a_target_of_the_whole_repository(self):
        tests = {line.strip() for line in Path(os.environ["ALL_TESTS"]).read_text().splitlines() if line.strip()}
        problems = []
        for mapping, old_target, old_name, new_target, new_name in rows():
            if old_target not in REMOVED_TARGETS:
                problems.append(f"{mapping}: {old_target} is not one of the removed targets")
            if new_target not in tests:
                problems.append(f"{mapping}: {new_target} is not a test of the repository")
            if not holders(new_target, new_name):
                problems.append(f"{mapping}: {new_name!r} is not in the sources of {new_target}")
        self.assertEqual(problems, [])

    # spec: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost [unit]
    def test_every_file_read_for_a_case_says_so_and_a_change_to_it_ends_the_recorded_pass(self):
        read = set(MAPPINGS.glob("*.tsv")) | {ROOT / "tools/tests/removed_cases.tsv"}
        for _, _, _, target, name in rows():
            read.update(holders(target, name))
            if target in SCRIPT_TESTS:
                read.add(ROOT / SCRIPT_TESTS[target])
        unmarked = sorted(str(source.relative_to(ROOT)) for source in read if not says_it_implements(source, "fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost"))
        self.assertEqual(unmarked, [])

    # spec: fake-hosts/real-hosts/the-tests-on-real-hosts-do-not-come-back [unit]
    def test_the_removed_targets_are_no_test_of_the_repository(self):
        tests = {line.strip() for line in Path(os.environ["ALL_TESTS"]).read_text().splitlines() if line.strip()}
        self.assertEqual(sorted(REMOVED_TARGETS & tests), [])

    # spec: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost [unit]
    def test_each_old_case_is_listed_once(self):
        old = [(target, name) for _, target, name, _, _ in rows()]
        self.assertEqual(len(old), len(set(old)))

    # spec: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost [unit]
    def test_the_cases_listed_are_exactly_the_ones_the_removed_targets_ran(self):
        ran = [tuple(line.split("\t")) for line in (ROOT / "tools/tests/removed_cases.tsv").read_text().splitlines() if line.strip() and not line.startswith("#")]
        self.assertEqual(len(ran), 44)
        self.assertEqual({target for target, _ in ran}, REMOVED_TARGETS)
        listed = sorted((target, name) for _, target, name, _, _ in rows())
        self.assertEqual(listed, sorted(ran))

    def test_a_case_found_only_outside_the_sources_of_its_target_is_not_found(self):
        self.assertFalse(holders("//agent-host:persistent_main_test", "sdk_owner::tests::stopping_the_owners_leaves_no_process_of_their_hosts"))
        self.assertFalse(holders("//crates/engine-sdk:engine_sdk_codex_test", "no_such_case_in_any_source"))


if __name__ == "__main__":
    unittest.main()
