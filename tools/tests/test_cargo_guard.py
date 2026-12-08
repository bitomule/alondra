#!/usr/bin/env python3
"""The repository's Claude Code hooks refuse cargo builds and remove a cargo target folder."""
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
SETTINGS = ROOT / ".claude/settings.json"
spec = importlib.util.spec_from_file_location("cargo_guard", ROOT / "tools/hooks/cargo_guard.py")
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


def bash(command):
    return {"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}}


class TrackedFiles:
    """git as the guard asks it: the checkout's root and the tracked files under a path."""

    def __init__(self, root, files):
        self.root, self.files = root, files

    def __call__(self, start, *args):
        if args[:2] == ("rev-parse", "--show-toplevel"):
            return str(self.root).encode() + b"\n"
        if args[:3] == ("ls-files", "-z", "--"):
            return b"\0".join(f.encode() for f in self.files if f == "Cargo.toml" or f.endswith("/Cargo.toml"))
        if args[:2] == ("ls-files", "--"):
            under = Path(args[2]).relative_to(self.root).as_posix() + "/"
            return "\n".join(f for f in self.files if f.startswith(under)).encode()
        raise AssertionError(f"unexpected git call {args}")


class BeforeACommand(unittest.TestCase):
    # spec: legacy.cargo-target/compiling-command-refused
    def test_a_cargo_command_that_compiles_is_denied_with_the_bazel_command(self):
        for command in [
            "cargo build",
            "cargo test -p alondra-core",
            "cd crates/core && cargo check",
            "cargo run --bin alondra",
            "cargo clippy --all-targets",
            "cargo +nightly build",
            "CARGO_TARGET_DIR=/tmp/t cargo build",
        ]:
            with self.subTest(command=command):
                reply = guard.before(bash(command))["hookSpecificOutput"]
                self.assertEqual(reply["permissionDecision"], "deny")
                self.assertIn("Cargo does not build in this repository", reply["permissionDecisionReason"])
                self.assertIn("bazelisk build //crates/<crate>:<target>", reply["permissionDecisionReason"])
                self.assertIn("bazelisk test", reply["permissionDecisionReason"])

    # spec: legacy.cargo-target/other-commands-run
    def test_other_commands_get_no_decision(self):
        for command in [
            "bazelisk test //crates/core:core_test",
            "cargo metadata --format-version 1",
            "cargo tree -p alondra-core",
            'grep -rn "cargo build" AGENTS.md',
        ]:
            with self.subTest(command=command):
                self.assertIsNone(guard.before(bash(command)))

    # spec: legacy.cargo-target/compiling-command-refused
    def test_the_settings_run_both_hooks_on_every_shell_command(self):
        hooks = json.loads(SETTINGS.read_text())["hooks"]
        for event, mode in [("PreToolUse", "before"), ("PostToolUse", "after")]:
            with self.subTest(event=event):
                [entry] = hooks[event]
                self.assertEqual(entry["matcher"], "Bash")
                [command] = entry["hooks"]
                self.assertEqual(command["type"], "command")
                self.assertTrue(command["command"].endswith(f'tools/hooks/cargo_guard.py" {mode}'))
                self.assertTrue(command["command"].startswith('[ ! -f "$CLAUDE_PROJECT_DIR/tools/hooks/cargo_guard.py" ] || '))


class AfterACommand(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.repo = Path(directory.name)
        (self.repo / "Cargo.toml").write_text("[workspace]\n")
        (self.repo / "docs/target").mkdir(parents=True)
        (self.repo / "docs/target/notes.md").write_text("tracked\n")
        real_git = guard.git
        guard.git = TrackedFiles(self.repo, ["Cargo.toml", "docs/target/notes.md"])
        self.addCleanup(setattr, guard, "git", real_git)

    def after(self):
        return guard.after({"hook_event_name": "PostToolUse", "tool_name": "Bash", "cwd": str(self.repo)})

    # spec: legacy.cargo-target/target-removed-after-command
    def test_a_target_folder_beside_cargo_toml_is_removed_and_its_size_reported(self):
        (self.repo / "target/debug").mkdir(parents=True)
        (self.repo / "target/debug/libcore.rlib").write_bytes(os.urandom(2_000_000))
        reply = self.after()
        self.assertFalse((self.repo / "target").exists())
        self.assertEqual(reply["decision"], "block")
        self.assertIn("Removed a cargo `target` folder", reply["reason"])
        self.assertIn(" MB)", reply["reason"])
        self.assertIn("builds only with Bazel", reply["reason"])

    # spec: legacy.cargo-target/target-removed-after-command
    def test_sizes_read_in_gigabytes_from_a_tenth_of_one(self):
        self.assertEqual(guard.readable(5_300_000_000), "5.3 GB")
        self.assertEqual(guard.readable(700_000_000), "0.7 GB")

    # spec: legacy.cargo-target/tracked-target-untouched
    def test_a_tracked_target_folder_stays_and_nothing_is_said(self):
        self.assertIsNone(self.after())
        self.assertEqual((self.repo / "docs/target/notes.md").read_text(), "tracked\n")


if __name__ == "__main__":
    unittest.main()
