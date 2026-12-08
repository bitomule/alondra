#!/usr/bin/env python3
"""The cases of the removed real-host tests still run, each in a target of `//...` on a fake host."""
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


if __name__ == "__main__":
    unittest.main()
