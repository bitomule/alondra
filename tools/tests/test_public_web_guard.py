#!/usr/bin/env python3
"""The guard refuses a change under web/ and lets every other change through."""
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("public_web_guard", Path(__file__).resolve().parents[1] / "public_web_guard.py")
public_web_guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(public_web_guard)


def runfile(*parts):
    root = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
    return root.joinpath(*parts)


class Repository:
    def __init__(self, directory):
        self.path = Path(directory)
        self.run("init", "--initial-branch=main")
        self.run("config", "user.email", "guard@example.invalid")
        self.run("config", "user.name", "Guard")
        self.write("README.md", "base")
        self.commit("base")

    def run(self, *arguments):
        subprocess.run(["git", "-C", str(self.path), *arguments], check=True, capture_output=True)

    def write(self, name, content):
        target = self.path / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content)

    def commit(self, message):
        self.run("add", "-A")
        self.run("commit", "-m", message)

    def branch(self):
        self.run("checkout", "-b", "change")


class PublicWebGuard(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR"))
        self.addCleanup(scratch.cleanup)
        self.repository = Repository(scratch.name)
        self.repository.branch()

    def verdict(self):
        return public_web_guard.main(self.repository.path, "main")

    def test_a_committed_change_under_web_is_refused(self):
        self.repository.write("web/app/page.tsx", "page")
        self.repository.commit("page")
        self.assertEqual(self.verdict(), 1)

    def test_an_uncommitted_change_under_web_is_refused(self):
        self.repository.write("web/app/page.tsx", "page")
        self.repository.run("add", "-A")
        self.assertEqual(self.verdict(), 1)

    def test_a_deletion_under_web_is_refused(self):
        self.repository.write("web/app/page.tsx", "page")
        self.repository.commit("page on main")
        self.repository.run("branch", "-f", "main")
        (self.repository.path / "web/app/page.tsx").unlink()
        self.repository.commit("remove page")
        self.assertEqual(self.verdict(), 1)

    def test_changes_elsewhere_pass(self):
        self.repository.write("crates/relay/src/lib.rs", "code")
        self.repository.write("docs/web/notes.md", "notes")
        self.repository.write("webhook.md", "not the web folder")
        self.repository.commit("elsewhere")
        self.assertEqual(self.verdict(), 0)

    def test_the_refusal_lists_the_files(self):
        message = public_web_guard.refusal(["web/a.ts", "web/b.ts"])
        self.assertIn("web/a.ts", message)
        self.assertIn("web/b.ts", message)


class ThisChange(unittest.TestCase):
    def test_this_branch_leaves_web_alone(self):
        repository = runfile("AGENTS.md").resolve().parent
        base = os.environ.get("PUBLIC_WEB_GUARD_BASE", public_web_guard.DEFAULT_BASE)
        self.assertEqual(public_web_guard.main(repository, base), 0)


if __name__ == "__main__":
    unittest.main()
