#!/usr/bin/env python3
"""The beta of a release against doubles of git, Bazel, App Store Connect and the /beta script.
`subprocess.run` is replaced, so no program starts and nothing leaves the test."""
import contextlib
import copy
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import beta

GROUPS = ("Internal Pilot", "Private Pilot")
BOTH = {"IOS": GROUPS, "MAC_OS": GROUPS}
MAKEFILE = "BETA_GROUP := Internal Pilot,Private Pilot\n"
APP_SOURCES = {
    "apple/iOS/Sources/Inbox.swift": "//apple:iOS/Sources/Inbox.swift",
    "apple/iOS/Sources/Old/Banner.swift": "//apple:iOS/Sources/Old/Banner.swift",
    "apple/macOS/Sources/MenuBar.swift": "//apple:macOS/Sources/MenuBar.swift",
    "apple/BUILD.bazel": "//apple:BUILD.bazel",
    "fixtures/views/cards/tasks-ios.json": "//fixtures/views:cards/tasks-ios.json",
    "fixtures/views/BUILD.bazel": "//fixtures/views:BUILD.bazel",
    "tools/shared.bzl": "//tools:shared.bzl",
    "tools/BUILD.bazel": "//tools:BUILD.bazel",
}
OTHER_FILES = ("Makefile", "MODULE.bazel", "Package.resolved", "Package.swift", "Cargo.toml", "version.bzl", "BUILD.bazel",
               "apple/iOS/Tests/InboxTests.swift", "crates/core/src/lib.rs", "crates/core/BUILD.bazel")


def versions(build, version="0.3.0"):
    return 'versions = struct(\n    version = "{}",\n    build_number = "{}",\n)\n'.format(version, build)


def shared_build(text):
    return int(text.split('build_number = "')[1].split('"')[0])


class World:
    """origin with its main and tags, App Store Connect, and every program the beta runs, in order."""

    def __init__(self, root):
        self.root = root
        files = {path: "first" for path in (*APP_SOURCES, *OTHER_FILES)}
        files |= {"Makefile": MAKEFILE, "tools/shared.bzl": versions(71)}
        self.main = [("🔖 Release 0.3.0 (71)", files)]
        self.tags = {"v0.3.0-71": 0}
        self.uploads = {71: copy.deepcopy(BOTH)}
        self.states = {}
        self.notes = {}
        self.calls = []
        self.events = []
        self.unanswered = 0
        self.merges_meanwhile = 0
        self.script_stops_at = None
        self.mac_tests_code = 0
        self.lost_locale = None
        self.checkouts = {}

    def commit(self, title, **changes):
        self.change(title, {path: "changed by " + title for path in changes.get("paths", ())}, changes.get("gone", ()))

    def change(self, title, written, gone=()):
        files = {path: text for path, text in self.main[-1][1].items() if path not in gone}
        self.main.append((title, files | written))

    def run(self, argv, cwd=None, check=False, capture_output=False, text=False):
        self.calls.append(tuple(argv))
        out, code = self.dispatch(argv, Path(cwd))
        if check and code:
            raise subprocess.CalledProcessError(code, argv, out, "refused")
        return subprocess.CompletedProcess(argv, code, out, "")

    def dispatch(self, argv, cwd):
        program, args = argv[0], argv[1:]
        if program == "git":
            return self.git(args, cwd)
        if program == "make":
            return self.increment(args, cwd)
        if program == "bazelisk":
            files = self.checkouts[cwd]["commits"][-1][1]
            return "\n".join([label for path, label in APP_SOURCES.items() if path in files]
                             + ["@swiftpkg_swift_collections//:Sources/Deque.swift", "Loading: 1 package"]), 0
        if program == "asc":
            return self.app_store_connect(args)
        if program == "bash":
            return "", self.beta_script(cwd)
        if program == sys.executable and args == ["tools/ci/pending_tests.py", "mac"]:
            return "", self.mac_tests_code
        raise AssertionError("Unexpected program: {}".format(argv))

    def git(self, args, cwd):
        if args[0] == "clone":
            checkout = Path(args[-1])
            self.checkouts[checkout] = {"commits": [], "tags": {}, "last": None}
            self.check_out_main(checkout)
            return "", 0
        if args[0] in ("config", "remote") or args[:2] == ["rev-parse", "--git-common-dir"]:
            return "ana@example.com\n", 0
        local = self.checkouts[cwd]
        if args[0] == "ls-remote":
            tag = args[2].removeprefix("refs/tags/")
            return ("c0ffee\trefs/tags/{}\n".format(tag) if tag in self.tags else ""), 0
        if args[0] == "fetch":
            if args[-1] != "main":
                local["last"] = self.tags[args[-1].split(":")[0].removeprefix("refs/tags/")]
            return "", 0
        if args[0] == "reset":
            self.check_out_main(cwd)
            return "", 0
        if args[0] == "diff":
            before, after = self.main[local["last"]][1], local["commits"][-1][1]
            status = {path: "D" if path not in after else "A" if path not in before else "M"
                      for path in {*before, *after} if before.get(path) != after.get(path)}
            return "".join("{}\0{}\0".format(kind, path) for path, kind in sorted(status.items())), 0
        if args[0] == "ls-files":
            return "\n".join(local["commits"][-1][1]), 0
        if args[0] == "log":
            paths, titles = args[args.index("--") + 1:], []
            for index in range(local["last"] + 1, len(local["commits"])):
                before, after = local["commits"][index - 1][1], local["commits"][index][1]
                if any(before.get(path) != after.get(path) for path in paths):
                    titles.insert(0, local["commits"][index][0])
            return "\n".join(titles), 0
        if args[0] == "tag":
            del local["tags"][args[-1]]
            return "", 0
        if args[0] == "push":
            return self.push(args, cwd, local)
        raise AssertionError("Unexpected git call: {}".format(args))

    def check_out_main(self, checkout):
        self.checkouts[checkout]["commits"] = list(self.main)
        for path, text in self.main[-1][1].items():
            (checkout / path).parent.mkdir(parents=True, exist_ok=True)
            (checkout / path).write_text(text)

    def push(self, args, cwd, local):
        if self.merges_meanwhile:
            self.merges_meanwhile -= 1
            self.commit("Another merge", paths=["crates/core/src/lib.rs"])
        if local["commits"][:-1] != self.main:
            return "", 1
        assert "--atomic" in args and args[-2] == "HEAD:refs/heads/main"
        self.main = list(local["commits"])
        self.tags[args[-1].removeprefix("refs/tags/")] = len(self.main) - 1
        self.events.append(("pushed", self.main[-1][0], args[-1]))
        return "", 0

    def increment(self, args, cwd):
        assert args[0] == "increment-version"
        number = int(args[1].removeprefix("NEW_BUILD="))
        (cwd / "tools/shared.bzl").write_text(versions(number))
        local = self.checkouts[cwd]
        local["commits"].append(("🔖 Release 0.3.0 ({})".format(number),
                                 local["commits"][-1][1] | {"tools/shared.bzl": versions(number)}))
        local["tags"]["v0.3.0-{}".format(number)] = True
        return "", 0

    def app_store_connect(self, args):
        if self.unanswered:
            self.unanswered -= 1
            return "", 1
        if args[:2] == ["builds", "test-notes"]:
            build = args[args.index("--build-id") + 1]
            return json.dumps({"data": [{"attributes": {"locale": locale, "whatsNew": text}}
                                        for locale, text in self.notes.get(build, {}).items()]}), 0
        assert args[:2] == ["builds", "list"], args
        data = [{"id": "{}-{}".format(platform, number),
                 "attributes": {"version": str(number), "processingState": self.states.get((number, platform), "VALID")},
                 "relationships": {"preReleaseVersion": {"data": {"type": "preReleaseVersions", "id": platform}},
                                   "betaGroups": {"data": [{"type": "betaGroups", "id": group} for group in groups]}}}
                for number, platforms in self.uploads.items() for platform, groups in platforms.items()]
        included = [{"type": "preReleaseVersions", "id": platform, "attributes": {"version": "0.3.0", "platform": platform}} for platform in BOTH]
        included += [{"type": "betaGroups", "id": group, "attributes": {"name": group}} for group in GROUPS]
        return json.dumps({"data": data, "included": included}) + '\n{"meta":{}}\n', 0

    def beta_script(self, cwd):
        """What the script of /beta leaves behind at each point where it can stop."""
        number = shared_build((cwd / "tools/shared.bzl").read_text())
        sent = (cwd / ".beta_notes").read_text()
        self.events.append(("script", number, sent))
        if self.script_stops_at == "build":
            return 1
        package = cwd / beta.MAC_PACKAGE
        package.parent.mkdir(parents=True)
        package.write_text("pkg")
        if self.script_stops_at == "iphone-upload":
            return 1
        self.uploads[number] = {"IOS": GROUPS}
        if self.script_stops_at == "mac-upload":
            return 1
        self.uploads[number]["MAC_OS"] = () if self.script_stops_at == "mac-groups" else GROUPS
        for platform in BOTH:
            self.notes["{}-{}".format(platform, number)] = {locale: "text" for locale in beta.locales(sent) if locale != self.lost_locale}
        return 1 if self.script_stops_at or self.lost_locale else 0

    def ran(self, program):
        return [call for call in self.calls if call[0] == program]


class BetaTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.checkout = self.root / "checkout"
        self.checkout.mkdir()
        self.world = World(self.root)
        script = self.root / "beta.sh"
        script.write_text("")
        for item in (mock.patch.object(beta, "ROOT", self.checkout), mock.patch.object(beta, "LOCK", self.root / "lock/beta.lock"),
                     mock.patch.object(subprocess, "run", self.world.run),
                     mock.patch.dict(os.environ, {"ALONDRA_BETA_SCRIPT": str(script)})):
            item.start()
            self.addCleanup(item.stop)

    def decision(self):
        with beta.clone_of_main() as checkout:
            return beta.decide(checkout, beta.uploaded_builds())

    def publish(self, notes=None):
        with contextlib.redirect_stdout(io.StringIO()):
            return beta.publish(notes)

    # spec: apple-beta/with-each-release/last-beta
    def test_the_last_beta_is_the_newest_one_both_platforms_have_in_every_group(self):
        for platforms, state, last in ((BOTH, "VALID", 72), ({"IOS": GROUPS}, "VALID", 71), ({"IOS": GROUPS, "MAC_OS": ()}, "VALID", 71),
                                       ({"IOS": GROUPS[:1], "MAC_OS": GROUPS}, "VALID", 71), (BOTH, "INVALID", 71)):
            with self.subTest(platforms=platforms, state=state):
                self.world.uploads[72] = platforms
                self.world.states[(72, "MAC_OS")] = state
                self.assertEqual(beta.last_beta(beta.uploaded_builds(), set(GROUPS)), beta.Beta((0, 3, 0), last))

    # spec: apple-beta/with-each-release/what-counts-as-a-change
    def test_a_beta_is_due_when_something_the_apps_are_made_of_changed(self):
        cases = {
            "iPhone source": (["apple/iOS/Sources/Inbox.swift"], [], True),
            "Mac source": (["apple/macOS/Sources/MenuBar.swift"], [], True),
            "new source": (["apple/iOS/Sources/New.swift"], [], True),
            "demo card outside apple/": (["fixtures/views/cards/tasks-ios.json"], [], True),
            "deleted source": ([], ["apple/iOS/Sources/Inbox.swift"], True),
            "deleted folder of sources": ([], ["apple/iOS/Sources/Old/Banner.swift"], True),
            "BUILD file of an app package": (["apple/BUILD.bazel"], [], True),
            "bzl file they load": (["tools/shared.bzl"], [], True),
            "Package.resolved": (["Package.resolved"], [], True),
            "Package.swift": (["Package.swift"], [], True),
            "MODULE.bazel": (["MODULE.bazel"], [], True),
            "test under apple/": (["apple/iOS/Tests/InboxTests.swift"], [], False),
            "deleted test under apple/": ([], ["apple/iOS/Tests/InboxTests.swift"], False),
            "BUILD file of a package that only lends a bzl": (["tools/BUILD.bazel"], [], False),
            "the daemon and its version": (["crates/core/src/lib.rs", "Cargo.toml", "version.bzl"], [], False),
            "deleted Rust file": ([], ["crates/core/src/lib.rs"], False),
            "nothing": ([], [], False),
        }
        first = list(self.world.main)
        for case, (paths, gone, due) in cases.items():
            with self.subTest(case), mock.patch.dict(APP_SOURCES, {"apple/iOS/Sources/New.swift": "//apple:iOS/Sources/New.swift"}):
                self.world.main = list(first)
                if paths or gone:
                    written = {path: versions(71, "0.4.0") if path == "tools/shared.bzl" else "changed" for path in paths}
                    self.world.change("A change", written, gone)
                self.assertIs(self.decision().due, due)

    # spec: apple-beta/with-each-release/unknown-origin-is-due
    def test_a_last_beta_without_its_tag_makes_a_beta_due(self):
        del self.world.tags["v0.3.0-71"]
        decision = self.decision()
        self.assertTrue(decision.due)
        self.assertIn("no tag v0.3.0-71", decision.reason)

    # spec: apple-beta/with-each-release/published-after-the-release
    def test_a_due_beta_reaches_both_platforms_in_both_groups_and_is_named(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.assertEqual(self.publish(), "Beta 0.3.0 (72) is on TestFlight for iPhone and Mac")
        self.assertEqual(self.world.uploads[72], BOTH)

    # spec: apple-beta/with-each-release/nothing-changed
    def test_without_changes_nothing_is_raised_built_or_uploaded(self):
        self.world.commit("Speed up the daemon (#8)", paths=["crates/core/src/lib.rs"])
        before = list(self.world.main)
        self.assertEqual(self.publish(), "The apps have not changed since beta 0.3.0 (71)")
        self.assertEqual((self.world.main, self.world.events), (before, []))
        self.assertEqual({call[1:3] for call in self.world.ran("asc")}, {("builds", "list")})
        self.assertEqual({call[1] for call in self.world.ran("bazelisk")}, {"query"})

    # spec: apple-beta/with-each-release/number-above-apple
    def test_the_number_goes_above_apple_and_reaches_main_with_its_tag_before_the_script_runs(self):
        self.world.change("Lower number", {"tools/shared.bzl": versions(69)})
        self.world.uploads = {70: BOTH}
        self.world.tags = {"v0.3.0-70": 0}
        self.publish()
        self.assertEqual(self.world.events[0], ("pushed", "🔖 Release 0.3.0 (71)", "refs/tags/v0.3.0-71"))
        self.assertEqual(self.world.events[1][:2], ("script", 71))
        self.assertEqual(self.world.main[-1][0], "🔖 Release 0.3.0 (71)")
        self.assertEqual(set(self.world.tags), {"v0.3.0-70", "v0.3.0-71"})
        [clone] = [call for call in self.world.ran("git") if call[1] == "clone"]
        self.assertIn("--no-tags", clone)
        self.assertFalse(Path(clone[-1]).is_relative_to(self.checkout), "Bazel would read the clone as packages of the checkout")

    # spec: apple-beta/with-each-release/main-moves-meanwhile
    def test_a_merge_that_lands_meanwhile_raises_the_number_again_on_the_new_main(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.merges_meanwhile = 2
        self.publish()
        self.assertEqual([title for title, _ in self.world.main[-3:]], ["Another merge", "Another merge", "🔖 Release 0.3.0 (72)"])
        self.assertEqual(self.world.uploads[72], BOTH)

    # spec: ci/mac-tests-before-publishing/a-mac-test-that-fails-stops-what-was-going-to-be-published
    def test_a_test_of_the_apps_that_fails_publishes_no_beta(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.mac_tests_code = 1
        main = list(self.world.main)
        with self.assertRaisesRegex(beta.BetaError, "apps or of macOS"):
            self.publish()
        self.assertEqual((self.world.events, self.world.ran("bash"), self.world.main), ([], [], main))

    # spec: apple-beta/with-each-release/main-moves-meanwhile
    def test_after_three_failed_pushes_nothing_is_built(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.merges_meanwhile = 3
        with self.assertRaisesRegex(beta.BetaError, "main kept moving"):
            self.publish()
        self.assertEqual((self.world.events, self.world.ran("bash")), ([], []))

    # spec: apple-beta/with-each-release/notes-from-the-releaser
    def test_the_given_notes_go_out_in_every_language(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        notes = self.root / "notes"
        notes.write_text("[en-US]\n- Faster inbox\n\n[de-DE]\n- Schnellerer Eingang\n\n[es-MX]\n- Bandeja más rápida\n")
        self.publish(beta.read_notes(notes))
        self.assertEqual(self.world.events[-1][2], notes.read_text())
        self.assertEqual(set(self.world.notes["IOS-72"]), {"en-US", "de-DE", "es-MX"})

    # spec: apple-beta/with-each-release/notes-from-the-releaser
    def test_notes_that_are_missing_or_empty_are_refused(self):
        empty = self.root / "empty"
        empty.write_text("[en-US]\n\n[es-MX]\n")
        for path in (self.root / "nowhere", empty):
            with self.assertRaisesRegex(beta.BetaError, path.name):
                beta.read_notes(path)

    # spec: apple-beta/with-each-release/notes-from-titles
    def test_without_notes_the_titles_of_the_app_changes_go_out(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.commit("Speed up the daemon (#8)", paths=["crates/core/src/lib.rs"])
        self.publish()
        self.assertEqual(self.world.events[-1][2], "[en-US]\n- Show the inbox faster\n")

    def test_long_notes_stop_at_the_limit_of_app_store_connect(self):
        notes = beta.notes_from(["x" * 100] * 100)
        self.assertLessEqual(len(notes) - len("[en-US]\n"), beta.NOTES_LIMIT)
        self.assertEqual(set(notes.splitlines()[1:]), {"- " + "x" * 100})

    # spec: apple-beta/with-each-release/failed-beta-keeps-the-release
    def test_each_failure_says_what_is_missing(self):
        reasons = {"build": "the build failed", "iphone-upload": "the iPhone app was not uploaded",
                   "mac-upload": "the Mac app was not uploaded", "mac-groups": "the Mac app did not reach its groups",
                   "review": "the /beta script did not finish"}
        for point, reason in reasons.items():
            with self.subTest(point):
                self.world.commit("Change before " + point, paths=["apple/iOS/Sources/Inbox.swift"])
                self.world.script_stops_at = point
                with self.assertRaises(beta.BetaError) as failure:
                    self.publish()
                self.assertEqual(str(failure.exception), reason)

    # spec: apple-beta/with-each-release/failed-beta-keeps-the-release
    def test_a_language_without_notes_is_named(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.lost_locale = "de-DE"
        with self.assertRaises(beta.BetaError) as failure:
            self.publish("[en-US]\n- Faster inbox\n[de-DE]\n- Schnellerer Eingang\n")
        self.assertEqual(str(failure.exception), "the notes in de-DE are missing")

    # spec: apple-beta/with-each-release/failed-beta-keeps-the-release
    def test_without_an_answer_from_app_store_connect_nothing_is_raised(self):
        self.world.unanswered = 3
        with self.assertRaises(beta.BetaError) as failure, contextlib.redirect_stderr(io.StringIO()):
            self.publish()
        self.assertEqual(str(failure.exception), "App Store Connect could not be read")
        self.assertEqual(self.world.events, [])

    def test_app_store_connect_is_asked_again_when_it_does_not_answer(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.unanswered = 2
        with contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(self.publish(), "Beta 0.3.0 (72) is on TestFlight for iPhone and Mac")
        self.assertEqual(errors.getvalue().splitlines(), ["App Store Connect, attempt 1 of 3: refused", "App Store Connect, attempt 2 of 3: refused"])

    # spec: apple-beta/with-each-release/failed-beta-is-tried-again
    def test_a_beta_that_stopped_halfway_goes_out_again_with_a_new_number(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        self.world.script_stops_at = "mac-upload"
        with self.assertRaises(beta.BetaError):
            self.publish()
        self.assertEqual(self.world.uploads[72], {"IOS": GROUPS})
        self.world.script_stops_at = None
        self.assertEqual(self.publish(), "Beta 0.3.0 (73) is on TestFlight for iPhone and Mac")
        self.assertEqual(self.world.uploads[73], BOTH)

    # spec: apple-beta/with-each-release/one-beta-at-a-time
    def test_a_second_beta_is_refused_while_one_runs(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        said = io.StringIO()
        with beta.only_beta(), self.assertRaisesRegex(beta.BetaError, "^Another beta is being published on this Mac$"):
            self.publish()
        self.assertEqual(self.world.calls, [])
        with beta.only_beta(), mock.patch("sys.argv", ["beta.py", "publish"]), contextlib.redirect_stderr(said):
            self.assertEqual(beta.command(), 1)
        self.assertIn("Another beta is being published on this Mac", said.getvalue())
        self.publish()
        self.assertEqual(self.world.uploads[72], BOTH)

    # spec: apple-beta/with-each-release/status-only-reads
    def test_the_status_says_what_a_beta_would_bring_and_changes_nothing(self):
        self.world.commit("Show the inbox faster (#7)", paths=["apple/iOS/Sources/Inbox.swift"])
        before = list(self.world.main)
        said = io.StringIO()
        with mock.patch("sys.argv", ["beta.py", "status"]), contextlib.redirect_stdout(said):
            self.assertEqual(beta.command(), 0)
        self.assertEqual(said.getvalue(), "Last beta: 0.3.0 (71)\nA beta is due. The apps changed since beta 0.3.0 (71): 1 files\n"
                                          "- Show the inbox faster\n")
        self.assertEqual((self.world.main, self.world.events), (before, []))
        self.assertEqual({call[0] for call in self.world.calls}, {"git", "asc", "bazelisk"})
        self.assertEqual({call[1] for call in self.world.ran("bazelisk")}, {"query"})


if __name__ == "__main__":
    unittest.main()
