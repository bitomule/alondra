#!/usr/bin/env python3
"""`make agent-sdk` moves every place that names the Agent SDK's version, or none."""
# implements: pinned-tools
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import tempfile
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"], os.environ["TEST_WORKSPACE"]) if "TEST_SRCDIR" in os.environ else Path(__file__).absolute().parents[2]
spec = importlib.util.spec_from_file_location("agent_sdk", ROOT / "tools/agent_sdk.py")
agent_sdk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(agent_sdk)


def version(patch):
    # Assembled so that raising the real SDK never rewrites this test.
    return f"0.3.{patch}"


OLD, CHOSEN, NEWEST = version(322), version(350), version(358)
LOCK = "agent-host/pnpm-lock.yaml"
NOTICES = "THIRD_PARTY_NOTICES.md"
SOURCE = "crates/engine/src/sdk.rs"


def stamp(root):
    return hashlib.sha256((root / LOCK).read_bytes()).hexdigest()


class Checkout:
    def __init__(self, root, pinned=OLD):
        self.root = root
        self.failing = None
        self.write(agent_sdk.MANIFEST, json.dumps({"dependencies": {agent_sdk.PACKAGE: pinned}}))
        self.write(LOCK, f"version: {pinned}\n")
        self.write(NOTICES, f"{stamp(root)}\n{agent_sdk.PACKAGE} {pinned}\n")
        self.write(SOURCE, f"/// `TerminalReason` of the SDK {pinned}.\n// Not it: 1{pinned}, {pinned}1\n")
        (root / "logo.png").write_bytes(b"\x89PNG\xff\x00")
        self.files = [agent_sdk.MANIFEST, LOCK, NOTICES, SOURCE, "logo.png"]

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def bytes(self):
        return {str(p.relative_to(self.root)): p.read_bytes() for p in self.root.rglob("*") if p.is_file()}

    def pinned(self):
        return json.loads((self.root / agent_sdk.MANIFEST).read_text())["dependencies"][agent_sdk.PACKAGE]

    def registry(self):
        if self.failing == "registry":
            raise OSError("timed out")
        return {"dist-tags": {"latest": NEWEST}, "versions": {v: {} for v in (OLD, CHOSEN, NEWEST)}}

    def lock(self, root):
        self.write(LOCK, f"version: {self.pinned()}\n")

    def notices(self, root, mode):
        if mode == "generate":
            self.write(NOTICES, f"{stamp(root)}\n{agent_sdk.PACKAGE} {self.pinned()}\n")
            if self.failing == "notices":
                raise OSError("no license")
        elif (root / NOTICES).read_text().splitlines()[0] != stamp(root):
            raise OSError("out of date")

    def run(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = agent_sdk.main(list(argv), self.root, self.registry, lambda _: self.files, self.lock, self.notices)
        return code, out.getvalue(), err.getvalue()


class AgentSdk(unittest.TestCase):
    def checkout(self, pinned=OLD):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        return Checkout(Path(directory.name), pinned)

    # spec: pinned-tools/agent-sdk/raises-everything [unit]
    def test_everything_that_names_the_version_moves_together(self):
        checkout = self.checkout()
        code, out, _ = checkout.run()
        self.assertEqual(code, 0)
        self.assertEqual(checkout.pinned(), NEWEST)
        self.assertEqual((checkout.root / LOCK).read_text(), f"version: {NEWEST}\n")
        checkout.notices(checkout.root, "check")
        self.assertEqual((checkout.root / SOURCE).read_text(), f"/// `TerminalReason` of the SDK {NEWEST}.\n// Not it: 1{OLD}, {OLD}1\n")
        for name in (agent_sdk.MANIFEST, LOCK, NOTICES):
            self.assertNotIn(OLD, (checkout.root / name).read_text())
        lines = out.splitlines()
        self.assertEqual(lines[0], f"Agent SDK {OLD} → {NEWEST}")
        self.assertEqual({line.strip() for line in lines[1:]}, {agent_sdk.MANIFEST, LOCK, NOTICES, SOURCE})

    # spec: pinned-tools/agent-sdk/a-given-version [unit]
    def test_a_version_can_be_chosen(self):
        checkout = self.checkout()
        self.assertEqual(checkout.run(CHOSEN)[0], 0)
        self.assertEqual(checkout.pinned(), CHOSEN)
        for name in (LOCK, NOTICES, SOURCE):
            self.assertIn(CHOSEN, (checkout.root / name).read_text())
        self.assertIn('tools/agent_sdk.py $(if $(VERSION),"$(VERSION)")', (ROOT / "Makefile").read_text())

    # spec: pinned-tools/agent-sdk/nothing-by-halves [unit]
    def test_when_it_cannot_finish_it_leaves_the_checkout_as_it_was(self):
        cases = [
            ("registry", (), "npm registry did not answer"),
            (None, (version(999),), "is not published"),
            ("notices", (), "licenses could not be generated"),
        ]
        for failing, argv, said in cases:
            with self.subTest(said):
                checkout = self.checkout()
                checkout.failing = failing
                before = checkout.bytes()
                code, _, err = checkout.run(*argv)
                self.assertEqual(code, 1)
                self.assertIn(said, err)
                self.assertEqual(checkout.bytes(), before)

    # spec: pinned-tools/agent-sdk/already-there [unit]
    def test_raising_it_to_the_version_it_has_changes_nothing(self):
        checkout = self.checkout(NEWEST)
        before = checkout.bytes()
        code, out, _ = checkout.run()
        self.assertEqual(code, 0)
        self.assertIn("already the newest", out)
        self.assertEqual(checkout.bytes(), before)


if __name__ == "__main__":
    unittest.main()
