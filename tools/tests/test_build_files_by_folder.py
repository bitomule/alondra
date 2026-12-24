#!/usr/bin/env python3
"""A filegroup takes its sources by folder, so a new file never edits a BUILD file to join one."""
import os
from pathlib import Path
import re
import unittest

SOURCES = (".rs", ".ts", ".swift", ".py", ".mjs", ".sh")
FILEGROUP = re.compile(r"(?m)^\s*(?:native\.)?filegroup\(")


def checkout():
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


def call_at(text, start):
    """The text of the call that opens at `start`, up to its closing parenthesis."""
    depth, quoted, i = 0, False, text.index("(", start)
    while True:
        c = text[i]
        if quoted:
            if c == "\\":
                i += 1
            elif c == '"':
                quoted = False
        elif c == '"':
            quoted = True
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                return text[start:i + 1]
        i += 1


def listed_sources(build):
    """Each filegroup that names two or more source files one by one, with those files."""
    found = []
    for match in FILEGROUP.finditer(build):
        call = call_at(build, match.start())
        name = re.search(r'name\s*=\s*"([^"]+)"', call)
        srcs = re.search(r"srcs\s*=\s*\[([^\]]*)\]", call)
        if not srcs:
            continue
        named = [f for f in re.findall(r'"([^"]+)"', srcs.group(1))
                 if f.endswith(SOURCES) and not f.startswith((":", "//", "@"))]
        if len(named) >= 2:
            found.append((name.group(1) if name else "?", named))
    return found


class BuildFilesByFolder(unittest.TestCase):
    # spec: ci/build-files/sources-by-folder [unit]
    def test_no_filegroup_names_its_sources_one_by_one(self):
        root = checkout()
        problems = []
        for build in sorted(root.rglob("BUILD.bazel")):
            relative = build.relative_to(root)
            for name, named in listed_sources(build.read_text()):
                problems.append(f"{relative.parent}:{name} names {', '.join(named)}; take them with glob() or :files")
        self.assertEqual(problems, [])
        self.assertGreater(sum(1 for _ in root.rglob("BUILD.bazel")), 20, "the test must read the checkout's BUILD files")

    # spec: ci/build-files/sources-by-folder [unit]
    def test_a_filegroup_that_lists_two_sources_is_reported(self):
        build = 'filegroup(\n    name = "task_files",\n    srcs = ["src/a.rs", "src/b.rs"],\n)\n'
        self.assertEqual(listed_sources(build), [("task_files", ["src/a.rs", "src/b.rs"])])

    # spec: ci/build-files/sources-by-folder [unit]
    def test_folders_labels_and_single_or_non_source_files_pass(self):
        build = (
            'filegroup(\n    name = "a",\n    srcs = glob(["src/**/*.rs"]),\n)\n'
            'filegroup(\n    name = "b",\n    srcs = ["//crates/x:files", ":tree"],\n)\n'
            'filegroup(\n    name = "c",\n    srcs = ["LICENSE.md", "Cargo.toml", "main.rs"],\n)\n'
        )
        self.assertEqual(listed_sources(build), [])


if __name__ == "__main__":
    unittest.main()
