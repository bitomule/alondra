#!/usr/bin/env python3
"""The guard refuses any change under web/ and lets an untouched web/ through."""
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("public_web_guard", Path(__file__).resolve().parents[1] / "public_web_guard.py")
public_web_guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(public_web_guard)


def runfile(*parts):
    root = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
    return root.joinpath(*parts)


class Tree(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR"))
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.write("web/app/page.tsx", "page")
        self.write("web/package.json", "{}")
        self.pinned = self.root / "pinned"
        self.pinned.write_text(public_web_guard.digest(self.root / "web") + "\n")

    def write(self, name, content):
        target = self.root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content)

    def verdict(self):
        return public_web_guard.main(self.root, self.pinned)

    def test_an_untouched_web_passes(self):
        self.assertEqual(self.verdict(), 0)

    def test_an_edited_file_is_refused(self):
        self.write("web/app/page.tsx", "edited")
        self.assertEqual(self.verdict(), 1)

    def test_an_added_file_is_refused(self):
        self.write("web/app/new.tsx", "new")
        self.assertEqual(self.verdict(), 1)

    def test_a_deleted_file_is_refused(self):
        (self.root / "web/package.json").unlink()
        self.assertEqual(self.verdict(), 1)

    def test_a_renamed_file_is_refused(self):
        (self.root / "web/package.json").rename(self.root / "web/package-copy.json")
        self.assertEqual(self.verdict(), 1)

    def test_changes_outside_web_pass(self):
        self.write("docs/web/notes.md", "notes")
        self.write("webhook.md", "not the web folder")
        self.assertEqual(self.verdict(), 0)


class ThisChange(unittest.TestCase):
    def test_this_branch_leaves_web_alone(self):
        self.assertEqual(public_web_guard.main(runfile(), runfile("tools", public_web_guard.PINNED)), 0)


if __name__ == "__main__":
    unittest.main()
