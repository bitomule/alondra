#!/usr/bin/env python3
# implements: ci
"""Every build but a release and CI compiles the repository's libraries and binaries incrementally, never
sandboxed; clippy never does and is cached everywhere; third-party crates keep their cache."""
import os
from pathlib import Path
import re
import unittest

EXTRA = "--@rules_rust//rust/settings:extra_rustc_flags="
CLIPPY = "--@rules_rust//rust/settings:clippy_flags="
MODIFY = "--modify_execution_info="
ADDITIVE = "common --incompatible_modify_execution_info_additive"
SWITCH = "--//bazel/incremental="
INCREMENTAL = re.compile(r"^-Cincremental=(.+)$")
RUSTC_RULE = "^(Rustc|RustcLink)$"
CLIPPY_RULE = "^Clippy$"
DROP_NO_CACHE = "-no-cache"
RUSTDOC_WRITER_RULE = "^RustdocTestWriter$"
NO_REMOTE = "+no-remote"
STATE = re.compile(r'^INCREMENTAL_STATE = "(.+)"$', re.M)


def checkout():
    """The checkout as this test declares it: the `tree` targets in its data, read from its runfiles."""
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


def settings(bazelrc, command):
    """The last value each rules_rust list setting takes for one `command` or `command:config` line."""
    values = {}
    for line in bazelrc.splitlines():
        parts = line.split(None, 1)
        if len(parts) == 2 and parts[0] == command:
            for name in (EXTRA, CLIPPY):
                if parts[1].startswith(name):
                    values[name] = [flag for flag in parts[1][len(name):].split(",") if flag]
    return values


def execution_info(bazelrc, command):
    """Every `--modify_execution_info` rule of one `command` or `command:config`, as a regex-to-tags map:
    with the additive flag each line adds to the ones before it."""
    rules = {}
    for line in bazelrc.splitlines():
        parts = line.split(None, 1)
        if len(parts) == 2 and parts[0] == command and parts[1].startswith(MODIFY):
            value = parts[1][len(MODIFY):]
            rules |= dict(rule.rsplit("=", 1) for rule in re.split(r",(?=\^)", value) if rule)
    return rules


def effective_execution_info(bazelrc, command):
    """The rules one `common:config` runs with: the shared ones and its own."""
    return execution_info(bazelrc, "common") | execution_info(bazelrc, command)


def switch(bazelrc, command):
    """The last value of the incremental switch for one `command` or `command:config`, if any."""
    value = None
    for line in bazelrc.splitlines():
        parts = line.split(None, 1)
        if len(parts) == 2 and parts[0] == command and parts[1].startswith(SWITCH):
            value = parts[1][len(SWITCH):]
    return value


def incremental_dirs(flags):
    return [match.group(1) for match in map(INCREMENTAL.match, flags) if match]


def plain(flags):
    return [flag for flag in flags if not INCREMENTAL.match(flag)]


class ReleaseConfigTests(unittest.TestCase):
    def setUp(self):
        root = checkout()
        self.rc = (root / ".bazelrc").read_text()
        self.default = settings(self.rc, "build")
        self.release = settings(self.rc, "build:release")
        self.ci = settings(self.rc, "build:ci")
        self.rustc_state = STATE.search((root / "bazel/rules/rust.bzl").read_text()).group(1)
        self.script = (root / "deploy/brew/local-release.py").read_text()

    def test_clippy_has_no_incremental_state_and_every_configuration_shares_its_flags(self):
        self.assertEqual(incremental_dirs(self.default[CLIPPY]), [])
        self.assertNotIn(CLIPPY, self.release)
        self.assertNotIn(CLIPPY, self.ci)

    def test_a_release_and_ci_compile_from_scratch(self):
        self.assertIsNone(switch(self.rc, "build"), "the switch defaults to incremental in its BUILD file")
        self.assertEqual(self.default.get(EXTRA), ["-Copt-level=0"], "build, run and test share it")
        for config, name in ((self.release, "build:release"), (self.ci, "build:ci")):
            self.assertEqual(switch(self.rc, name), "false")
            self.assertEqual(config.get(EXTRA), [])

    def test_clippy_is_cached_in_every_configuration(self):
        for config in ("common", "common:release", "common:ci"):
            self.assertEqual(effective_execution_info(self.rc, config).get(CLIPPY_RULE), DROP_NO_CACHE,
                             f"{config} runs clippy without incremental state, so its result is cacheable")

    def test_a_doctest_script_that_embeds_the_xcode_of_its_machine_never_enters_the_remote_cache(self):
        for config in ("common", "common:release", "common:ci"):
            self.assertEqual(effective_execution_info(self.rc, config).get(RUSTDOC_WRITER_RULE), NO_REMOTE,
                             f"{config} would share a script that holds the developer directory of the runner")

    def test_incremental_compiles_never_run_sandboxed(self):
        for mnemonic in ("Rustc", "Clippy"):
            self.assertIn(f"build --strategy={mnemonic}=worker,local\n", self.rc)

    def test_third_party_crates_keep_their_cache_in_every_configuration(self):
        self.assertIn(ADDITIVE + "\n", self.rc)
        for rule, tags in execution_info(self.rc, "common").items():
            if tags != DROP_NO_CACHE:
                self.assertNotRegex(rule, "Rustc", "the third-party crates would lose their cache")
        for config in ("common:release", "common:ci"):
            self.assertEqual(execution_info(self.rc, config), {RUSTC_RULE: DROP_NO_CACHE},
                             f"{config} adds to the shared list, never a copy of it that drifts")

    def test_a_release_and_ci_cache_the_crates_of_this_repository_and_development_does_not(self):
        for config in ("common:release", "common:ci"):
            self.assertEqual(execution_info(self.rc, config).get(RUSTC_RULE), DROP_NO_CACHE,
                             f"{config} compiles from scratch, so its rlibs must reach the remote cache")
        self.assertNotIn(RUSTC_RULE, execution_info(self.rc, "common"),
                         "an incremental rlib must never enter a cache")

    def test_every_bazel_call_of_a_release_uses_the_release_config(self):
        self.assertIn("RELEASE_CONFIG = '--config=release'", self.script)
        calls = re.findall(r"run\('bazelisk'[^\n]*", self.script)
        self.assertEqual(calls, ["run('bazelisk', *CACHE.startup, command, RELEASE_CONFIG, *CACHE.configs, *args, *CACHE.last, capture=capture, env=environment)"])
        self.assertIn("CACHE = Cache(configs=('--config=upload',))", self.script)

    def test_the_settings_reader_takes_the_last_value_and_an_empty_one(self):
        rc = f"build {EXTRA}-Cincremental=a\nbuild:release {EXTRA}\nbuild {EXTRA}-Cincremental=b,-Cx\n"
        self.assertEqual(settings(rc, "build")[EXTRA], ["-Cincremental=b", "-Cx"])
        self.assertEqual(settings(rc, "build:release")[EXTRA], [])

    def test_the_execution_info_reader_splits_rules_and_adds_every_line(self):
        rc = f"common {MODIFY}^(A|B)$=+x,^(C)$=+y\n"
        self.assertEqual(execution_info(rc, "common"), {"^(A|B)$": "+x", "^(C)$": "+y"})
        rc += f"common:ci {MODIFY}^(A|B)$=+x\ncommon {MODIFY}^(D)$=+z\n"
        self.assertEqual(execution_info(rc, "common"), {"^(A|B)$": "+x", "^(C)$": "+y", "^(D)$": "+z"})
        self.assertEqual(execution_info(rc, "common:ci"), {"^(A|B)$": "+x"})


if __name__ == "__main__":
    unittest.main()
