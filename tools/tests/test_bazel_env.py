#!/usr/bin/env python3
"""The pinned developer tools reach PATH without a manual step, and starting one never runs Bazel."""
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
sys.path.insert(0, str(ROOT / "bazel/env"))
import foreign_tools  # noqa: E402
import launcher  # noqa: E402


def executable(path):
    return bool((ROOT / path).stat().st_mode & stat.S_IXUSR)


class BazelEnv(unittest.TestCase):
    def test_bazelisk_runs_the_wrapper(self):
        self.assertIn("USE_BAZEL_WRAPPER=true", (ROOT / ".bazeliskrc").read_text().splitlines())
        self.assertTrue(executable("tools/bazel"))
        self.assertTrue((ROOT / "tools/bazel").is_file(), "tools/bazel must be the wrapper file, not a package")

    def test_scripts_are_executable(self):
        for path in ["bazel/env/launcher.py", "bazel/env/ensure.sh", "bazel/env/foreign_tools.py"]:
            self.assertTrue(executable(path), path)

    def test_the_wrapper_installs_a_launcher_for_every_pinned_tool(self):
        tools = set(json.loads((ROOT / "bazel/env/pins.json").read_text()))
        installed = set(re.search(r"for tool in ([^;]+); do", (ROOT / "tools/bazel").read_text()).group(1).split())
        self.assertEqual(tools, installed)

    def test_launchers_and_wrapper_agree_on_the_marker_that_proves_a_file_is_theirs(self):
        marker = "alondra-bazel-env-launcher"
        for path in ["bazel/env/launcher.py", "tools/bazel"]:
            self.assertIn(marker, (ROOT / path).read_text(), path)

    def test_the_marker_foreign_tools_looks_for_is_the_launchers(self):
        self.assertIn(foreign_tools.MARKER, (ROOT / "bazel/env/launcher.py").read_bytes())

    def test_the_wrapper_reports_foreign_files_without_replacing_them(self):
        wrapper = (ROOT / "tools/bazel").read_text()
        self.assertIn("foreign_tools.py", wrapper)
        self.assertIn('install -m 755 "$root/bazel/env/launcher.py" "$target"', wrapper)
        self.assertLess(wrapper.index("continue\n\t\tcmp"), wrapper.index("install -m 755"))

    # spec: pinned-tools/pinned-tools/bazel-commands-prepare-first [unit]
    def test_a_bazel_command_prepares_the_pinned_tools_before_it_runs(self):
        wrapper = (ROOT / "tools/bazel").read_text()
        stops = wrapper.index("clean | shutdown | version | help)")
        prepares = wrapper.index('"$root/bazel/env/ensure.sh"')
        runs = wrapper.rindex('exec "${BAZEL_REAL')
        self.assertLess(stops, prepares)
        self.assertLess(prepares, runs)
        self.assertIn('if [ -z "${CI:-}" ]', wrapper[:prepares])
        self.assertIn('launcher.py" --prepare', (ROOT / "bazel/env/ensure.sh").read_text())


class ForeignTools(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.bin = Path(self.directory.name) / "bin"
        self.bin.mkdir()
        self.source = Path("bazel/env/launcher.py")

    def write(self, name, content, directory=None):
        path = (directory or self.bin) / name
        path.write_bytes(content)
        path.chmod(0o755)
        return path

    def problems(self, target, path_dirs=None):
        dirs = path_dirs if path_dirs is not None else [str(self.bin)]
        return foreign_tools.problems("simpool", target, self.source, dirs)

    def test_a_missing_file_is_nothing_to_report(self):
        self.assertEqual(self.problems(self.bin / "simpool"), [])

    def test_the_launcher_is_not_foreign(self):
        target = self.write("simpool", (ROOT / "bazel/env/launcher.py").read_bytes())
        self.assertEqual(self.problems(target), [])

    def test_a_binary_in_place_is_reported_with_the_way_to_replace_it(self):
        target = self.write("simpool", b"\xcf\xfa\xed\xfe binary")
        (message,) = self.problems(target)
        self.assertIn(str(target), message)
        self.assertIn("Mach-O executable", message)
        self.assertIn(f"mv '{target}' '{target}.bak'", message)
        self.assertIn(f"install -m 755 '{self.source}' '{target}'", message)
        self.assertEqual(target.read_bytes(), b"\xcf\xfa\xed\xfe binary")

    def test_a_foreign_script_is_reported(self):
        target = self.write("simpool", b"#!/bin/sh\n")
        (message,) = self.problems(target)
        self.assertIn("not the launcher", message)
        self.assertIn("script", message)

    def test_a_copy_ahead_of_the_launcher_on_path_is_reported(self):
        other = Path(self.directory.name) / "other"
        other.mkdir()
        target = self.write("simpool", (ROOT / "bazel/env/launcher.py").read_bytes())
        ahead = self.write("simpool", b"#!/bin/sh\n", other)
        (message,) = self.problems(target, [str(other), str(self.bin)])
        self.assertIn(str(ahead), message)

    def test_a_copy_behind_the_launcher_on_path_is_not_reported(self):
        other = Path(self.directory.name) / "other"
        other.mkdir()
        target = self.write("simpool", (ROOT / "bazel/env/launcher.py").read_bytes())
        self.write("simpool", b"#!/bin/sh\n", other)
        self.assertEqual(self.problems(target, [str(self.bin), str(other)]), [])

BUILT = b"simpool built by Bazel\n"
PINNED = hashlib.sha256(BUILT).hexdigest()


class PinnedTools(unittest.TestCase):
    """Bazel is a counter: a test that starts no program can tell whether a step would run it."""

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.tmp = Path(self.directory.name)
        self.cache = self.tmp / "cache"
        self.other = self.tmp / "other"
        self.other.mkdir()
        self.environ = {"HOME": str(self.tmp / "home"), "ALONDRA_TOOLS_CACHE": str(self.cache), "PATH": str(self.other)}
        self.built = self.tmp / "built-simpool"
        self.built.write_bytes(BUILT)
        self.bazel_runs = []
        bazel = mock.patch.object(launcher, "run_bazel", self.bazel)
        bazel.start()
        self.addCleanup(bazel.stop)
        self.executed = []
        execv = mock.patch.object(launcher.os, "execv", lambda program, args: self.executed.append((str(program), args)))
        execv.start()
        self.addCleanup(execv.stop)
        cwd = os.getcwd()
        self.addCleanup(os.chdir, cwd)

    def bazel(self, root, environ):
        self.bazel_runs.append(root)
        return launcher.store_all(root, environ, [("simpool", str(self.built))])

    def checkout(self, name, sha256=PINNED):
        root = self.tmp / name
        (root / ".git").mkdir(parents=True)
        (root / "bazel/env").mkdir(parents=True)
        (root / "bazel/env/pins.json").write_text(json.dumps({"simpool": {"url": "https://example.com/simpool", "sha256": sha256}}))
        return root

    def program(self, folder, content):
        path = folder / "simpool"
        path.write_bytes(content)
        path.chmod(0o755)
        return path

    def run_simpool(self, folder, *arguments):
        os.chdir(folder)
        stderr = io.StringIO()
        with mock.patch.dict(os.environ, self.environ, clear=True), contextlib.redirect_stderr(stderr):
            code = launcher.main(["simpool", *arguments])
        return code, stderr.getvalue()

    def prepare(self, root):
        with contextlib.redirect_stderr(io.StringIO()):
            return launcher.prepare(root, self.environ)

    # spec: pinned-tools/pinned-tools/prepared-version-starts-without-bazel [unit]
    def test_two_checkouts_with_a_prepared_version_start_the_tool_without_bazel(self):
        first, second = self.checkout("first"), self.checkout("second")
        self.assertEqual(self.prepare(first), 0)
        self.bazel_runs.clear()
        prepared = str(self.cache / "simpool" / PINNED / "simpool")

        for folder in (first, second / "bazel"):
            self.run_simpool(folder, "status")

        self.assertEqual(self.executed, [(prepared, [prepared, "status"])] * 2)
        self.assertEqual(self.bazel_runs, [])

    # spec: pinned-tools/pinned-tools/new-version-prepared-once [unit]
    def test_a_new_pinned_version_is_prepared_once_for_the_whole_mac(self):
        first, second = self.checkout("first"), self.checkout("second")

        self.assertEqual(self.prepare(first), 0)
        self.assertEqual(self.prepare(second), 0)

        self.assertEqual(self.bazel_runs, [first])
        prepared = self.cache / "simpool" / PINNED / "simpool"
        self.assertTrue(prepared.stat().st_mode & 0o111)
        self.assertEqual(hashlib.sha256(prepared.read_bytes()).hexdigest(), PINNED)

    # spec: pinned-tools/pinned-tools/prepared-copy-matches-the-pin [unit]
    def test_a_built_file_that_does_not_match_the_pin_is_not_kept(self):
        other = hashlib.sha256(b"another release\n").hexdigest()
        root = self.checkout("first", other)
        stderr = io.StringIO()

        with contextlib.redirect_stderr(stderr):
            code = launcher.store_all(root, self.environ, [("simpool", str(self.built))])

        self.assertEqual(code, 1)
        self.assertIn(other, stderr.getvalue())
        self.assertIn(PINNED, stderr.getvalue())
        self.assertFalse((self.cache / "simpool" / other).exists())

    # spec: pinned-tools/pinned-tools/unprepared-version-fails-fast [unit]
    def test_a_version_that_is_not_prepared_fails_at_once_and_says_how_to_prepare_it(self):
        root = self.checkout("first")
        self.program(self.other, b"#!/bin/sh\n")

        code, stderr = self.run_simpool(root, "status")

        self.assertEqual(code, 1)
        self.assertEqual(self.executed, [])
        self.assertEqual(self.bazel_runs, [])
        self.assertEqual(stderr, f'simpool: the pinned simpool (sha256 {PINNED[:12]}) is not prepared on this Mac; run "make tools" in {root.resolve()}\n')

    # spec: pinned-tools/pinned-tools/outside-a-pinning-repo-uses-path [unit]
    def test_outside_a_repository_that_pins_it_the_launcher_runs_the_next_copy_on_path(self):
        launchers = self.tmp / "launchers"
        launchers.mkdir()
        self.program(launchers, (ROOT / "bazel/env/launcher.py").read_bytes())
        other = self.program(self.other, b"#!/bin/sh\n")
        self.environ["PATH"] = f"{launchers}:{self.other}"
        outside = self.tmp / "outside"
        outside.mkdir()

        code, _ = self.run_simpool(outside, "status")

        self.assertEqual(self.executed, [(str(other), [str(other), "status"])])
        self.assertEqual(self.bazel_runs, [])


if __name__ == "__main__":
    unittest.main()
