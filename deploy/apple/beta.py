#!/usr/bin/env python3
# implements: apple-beta/with-each-release
"""The TestFlight beta of the iPhone and Mac apps that goes with a release: decides whether one is
due since the last beta and publishes it with the script of the /beta skill."""
import argparse
import collections
import contextlib
import fcntl
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import GateError, read_versions  # noqa: E402
from version_guard import APP_ID, parse_version  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
BETA_SCRIPT = Path("~/.claude/skills/beta/scripts/beta.sh")
LOCK = Path("~/Library/Caches/Alondra/releases/beta.lock")
PLATFORMS = {"IOS": "iPhone", "MAC_OS": "Mac"}
MAC_PACKAGE = ".beta-build/macos/Alondra.pkg"
REFUSED_STATES = {"FAILED", "INVALID"}
APPS = "deps(//apple:AlondraiOS + //apple:AlondraMac)"
APP_FILES_QUERY = 'let app = {} in kind("source file", $app) + buildfiles($app)'.format(APPS)
DEPENDENCY_PINS = {"MODULE.bazel", "Package.resolved", "Package.swift"}
LAST_BETA_REF = "refs/alondra/last-beta"
RELEASE_TITLE = "🔖 Release"
PUSH_ATTEMPTS = 3
READ_ATTEMPTS = 3
# App Store Connect takes at most 4000 characters of notes in each language.
NOTES_LIMIT = 4000

Build = collections.namedtuple("Build", "id version number platform state groups")
Beta = collections.namedtuple("Beta", "version number")
Due = collections.namedtuple("Due", "due reason last titles")


class BetaError(RuntimeError):
    """Why there is no beta, in words the maintainer reads."""


def name(beta):
    return "{} ({})".format(".".join(map(str, beta.version)), beta.number)


def tag_name(version, number):
    return "v{}-{}".format(version, number)


def run(*args, cwd=ROOT):
    return subprocess.run(list(map(str, args)), cwd=cwd, check=True, capture_output=True, text=True).stdout


def stream(*args, cwd=ROOT):
    """Runs a program whose output the maintainer follows; True when it ends well."""
    return subprocess.run(list(map(str, args)), cwd=cwd).returncode == 0


def app_store_connect(*args):
    """What App Store Connect answers to a read, asked again when it does not: some of its answers
    take longer than `asc` waits."""
    for attempt in range(1, READ_ATTEMPTS + 1):
        try:
            return json.JSONDecoder().raw_decode(run("asc", *args, "--output", "json").lstrip())[0]
        except (subprocess.CalledProcessError, OSError, ValueError) as error:
            detail = (getattr(error, "stderr", None) or str(error)).strip()
            print("App Store Connect, attempt {} of {}: {}".format(attempt, READ_ATTEMPTS, detail), file=sys.stderr)
    raise BetaError("App Store Connect could not be read")


def uploaded_builds():
    document = app_store_connect("builds", "list", "--app", APP_ID, "--include", "preReleaseVersion,betaGroups", "--paginate")
    included = {(item["type"], item["id"]): item["attributes"] for item in document.get("included", [])}
    builds = []
    for item in document.get("data", []):
        related = item.get("relationships") or {}
        version = (related.get("preReleaseVersion") or {}).get("data") or {}
        release = included.get(("preReleaseVersions", version.get("id")))
        number = str(item["attributes"].get("version", ""))
        if not release or not number.isdigit():
            continue
        groups = {included[("betaGroups", group["id"])]["name"]
                  for group in (related.get("betaGroups") or {}).get("data") or [] if ("betaGroups", group["id"]) in included}
        builds.append(Build(item["id"], parse_version(release["version"]), int(number), release["platform"],
                            item["attributes"].get("processingState"), groups))
    return builds


def beta_groups(checkout):
    line = re.search(r"^BETA_GROUP *:= *(.+)$", (checkout / "Makefile").read_text(), re.M)
    return {group.strip() for group in line[1].split(",")}


def reached(builds, version, number, platform, groups):
    return any(build.version == version and build.number == number and build.platform == platform
               and build.state not in REFUSED_STATES and groups <= build.groups for build in builds)


def last_beta(builds, groups):
    """The newest build both platforms have in every group, or None."""
    complete = [Beta(version, number) for version, number in {(build.version, build.number) for build in builds}
                if all(reached(builds, version, number, platform, groups) for platform in PLATFORMS)]
    return max(complete, default=None)


def app_files(checkout):
    """The files of the repository the two apps are made of, as Bazel lists them. A BUILD file is one
    of them only in a package that gives the apps a source: the others only load what those use."""
    labels = [line[2:] for line in run("bazelisk", "query", "--notool_deps", "--noimplicit_deps", "--output=label",
                                       APP_FILES_QUERY, cwd=checkout).splitlines() if line.startswith("//")]
    files = {tuple(label.split(":", 1)) for label in labels}
    sources = {package for package, file in files if not is_build_code(file)}
    return {str(PurePosixPath(package) / file) for package, file in files
            if not is_build_file(file) or package in sources}


def is_build_file(path):
    return PurePosixPath(path).name in ("BUILD", "BUILD.bazel")


def is_build_code(path):
    return is_build_file(path) or path.endswith(".bzl")


def changes_since(checkout, base):
    """Every path that differs between two commits, with whether it is gone."""
    fields = iter(run("git", "diff", "--no-renames", "--name-status", "-z", base, "HEAD", cwd=checkout).split("\0"))
    return {path: status == "D" for status, path in zip(fields, fields)}


def app_changes(changes, files, packages):
    """The changes that reach the apps. Bazel no longer lists a deleted file: it was theirs when files
    of theirs are left in or below its folder, or directly in a folder above it, inside its package."""
    sources = [PurePosixPath(file) for file in files if not is_build_code(file)]
    direct = {str(source.parent) for source in sources}
    above = {str(folder) for source in sources for folder in source.parents} - packages

    def was_theirs(path):
        folders = list(map(str, PurePosixPath(path).parents))
        if folders[0] in above:
            return True
        for folder in folders:
            if folder in direct:
                return True
            if folder in packages:
                return False
        return False

    return sorted(path for path, gone in changes.items()
                  if path in DEPENDENCY_PINS or path in files or (gone and was_theirs(path)))


def titles_of(checkout, base, paths):
    subjects = run("git", "log", "--no-merges", "--format=%s", base + "..HEAD", "--", *paths, cwd=checkout).splitlines()
    return [re.sub(r" \(#\d+\)$", "", subject) for subject in subjects if not subject.startswith(RELEASE_TITLE)]


def fetch_last_beta(checkout, beta):
    tag = tag_name(".".join(map(str, beta.version)), beta.number)
    if not run("git", "ls-remote", "origin", "refs/tags/" + tag, cwd=checkout).strip():
        return tag, False
    run("git", "fetch", "origin", "refs/tags/{}:{}".format(tag, LAST_BETA_REF), cwd=checkout)
    return tag, True


def decide(checkout, builds):
    """Whether a beta is due on the commit checked out, and why."""
    last = last_beta(builds, beta_groups(checkout))
    if last is None:
        return Due(True, "No beta has reached iPhone and Mac in every group", None, [])
    tag, known = fetch_last_beta(checkout, last)
    if not known:
        return Due(True, "The commit of beta {} is unknown: origin has no tag {}".format(name(last), tag), last, [])
    packages = {str(PurePosixPath(path).parent) for path in run("git", "ls-files", cwd=checkout).splitlines() if is_build_file(path)}
    changed = app_changes(changes_since(checkout, LAST_BETA_REF), app_files(checkout), packages)
    if not changed:
        return Due(False, "The apps have not changed since beta " + name(last), last, [])
    return Due(True, "The apps changed since beta {}: {} files".format(name(last), len(changed)), last,
               titles_of(checkout, LAST_BETA_REF, changed))


@contextlib.contextmanager
def clone_of_main():
    """A clone of main of its own, so the checkout of the release stays as it is and the only tag
    there is to push is the beta's. It builds in the output base of this checkout, and stays out of
    it because Bazel would read the clone as packages of the checkout."""
    clones = LOCK.expanduser().parent
    clones.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="beta-", dir=clones) as directory:
        checkout = Path(directory) / "alondra"
        run("git", "clone", "--quiet", "--no-tags", "--single-branch", "--branch", "main",
            "--reference", (ROOT / run("git", "rev-parse", "--git-common-dir").strip()).resolve(),
            "--config", "user.name=" + run("git", "config", "user.name").strip(),
            "--config", "user.email=" + run("git", "config", "user.email").strip(),
            run("git", "remote", "get-url", "origin").strip(), checkout)
        output_base = ROOT / ".bazelrc.local"
        if output_base.is_file():
            shutil.copyfile(output_base, checkout / output_base.name)
        yield checkout


@contextlib.contextmanager
def only_beta():
    path = LOCK.expanduser()
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise BetaError("Another beta is being published on this Mac") from None
        yield


def read_notes(path):
    """The text of a notes file, refused when no [locale] section has any."""
    try:
        text = Path(path).read_text()
    except OSError as error:
        raise BetaError("The beta notes {} cannot be read".format(path)) from error
    if not locales(text):
        raise BetaError("The beta notes {} have no [locale] section with text".format(path))
    return text


def locales(notes):
    """The locales whose section has text, in the format the /beta script reads."""
    found, locale = [], None
    for line in notes.splitlines():
        header = re.fullmatch(r"\[([A-Za-z0-9_-]+)\]", line.strip())
        if header:
            locale = header[1]
        elif line.strip() and locale and locale not in found:
            found.append(locale)
    return found


def notes_from(titles):
    lines, size = [], 0
    for title in titles or ["Update of the iPhone and Mac apps"]:
        size += len(title) + 3
        if size > NOTES_LIMIT:
            break
        lines.append("- " + title)
    return "\n".join(["[en-US]", *lines, ""])


def raise_build_number(checkout, builds):
    """Leaves main on origin with a build number above every uploaded one, and its tag."""
    for _ in range(PUSH_ATTEMPTS):
        run("git", "fetch", "--quiet", "origin", "main", cwd=checkout)
        run("git", "reset", "--quiet", "--hard", "origin/main", cwd=checkout)
        version, current = read_versions(checkout / "tools/shared.bzl")
        number = max([int(current), *(build.number for build in builds)]) + 1
        tag = tag_name(version, number)
        try:
            run("make", "increment-version", "NEW_BUILD={}".format(number), cwd=checkout)
        except subprocess.CalledProcessError as error:
            raise BetaError("the build number could not be raised: " + (error.stderr or "").strip()) from error
        try:
            run("git", "push", "--quiet", "--atomic", "origin", "HEAD:refs/heads/main", "refs/tags/" + tag, cwd=checkout)
            return Beta(parse_version(version), number)
        except subprocess.CalledProcessError:
            run("git", "tag", "--delete", tag, cwd=checkout)
    raise BetaError("main kept moving while its build number was being raised")


def keep_the_tag(checkout, beta):
    """The beta the /beta script built: when main moved right after the number was raised, the script
    raised it once more, and origin still lacks that tag."""
    version, number = read_versions(checkout / "tools/shared.bzl")
    built = Beta(parse_version(version), int(number))
    if built != beta:
        run("git", "push", "--quiet", "origin", "refs/tags/" + tag_name(version, number), cwd=checkout)
    return built


def missing_notes(build, wanted):
    document = app_store_connect("builds", "test-notes", "list", "--build-id", build.id)
    written = {item["attributes"]["locale"] for item in document.get("data", []) if item["attributes"].get("whatsNew")}
    return [locale for locale in wanted if locale not in written]


def why_it_failed(checkout, beta, groups, notes):
    """What the /beta script left undone, read from what exists and not from its output."""
    if not (checkout / MAC_PACKAGE).is_file():
        return "the build failed"
    builds = uploaded_builds()
    mine = [build for build in builds if build[1:3] == beta]
    for platform, device in PLATFORMS.items():
        if not any(build.platform == platform for build in mine):
            return "the {} app was not uploaded".format(device)
        if not reached(builds, *beta, platform, groups):
            return "the {} app did not reach its groups".format(device)
    missing = [locale for locale in locales(notes) if any(locale in missing_notes(build, [locale]) for build in mine)]
    if missing:
        return "the notes in {} are missing".format(", ".join(missing))
    return "the /beta script did not finish"


def publish(notes=None):
    """Publishes a beta when one is due; returns the line that says what happened."""
    script = Path(os.environ.get("ALONDRA_BETA_SCRIPT") or BETA_SCRIPT).expanduser()
    try:
        with only_beta(), clone_of_main() as checkout:
            builds = uploaded_builds()
            decision = decide(checkout, builds)
            if not decision.due:
                return decision.reason
            print(decision.reason, flush=True)
            if not script.is_file():
                raise BetaError("the /beta script is not at {}".format(script))
            if not stream(sys.executable, "tools/ci/pending_tests.py", "mac", cwd=checkout):
                raise BetaError("a test of the apps or of macOS did not pass")
            notes = notes or notes_from(decision.titles)
            beta = raise_build_number(checkout, builds)
            (checkout / ".beta_notes").write_text(notes)
            finished = stream("bash", script, cwd=checkout)
            beta = keep_the_tag(checkout, beta)
            if not finished:
                raise BetaError(why_it_failed(checkout, beta, beta_groups(checkout), notes))
            return "Beta {} is on TestFlight for iPhone and Mac".format(name(beta))
    except subprocess.CalledProcessError as error:
        raise BetaError("{} failed: {}".format(" ".join(map(str, error.cmd[:2])), (error.stderr or "").strip()[-300:])) from error


def status():
    with clone_of_main() as checkout:
        decision = decide(checkout, uploaded_builds())
    return "\n".join([
        "Last beta: " + (name(decision.last) if decision.last else "none"),
        ("A beta is due. " if decision.due else "No beta is due. ") + decision.reason,
        *("- " + title for title in decision.titles)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("status", help="Say whether a beta is due and which changes it would bring")
    publisher = modes.add_parser("publish", help="Publish a beta when one is due")
    publisher.add_argument("--notes", type=Path, help="Notes for the testers, one [locale] section per language")
    args = parser.parse_args()
    if args.mode == "status":
        print(status())
        return
    print(publish(read_notes(args.notes) if args.notes else None))


def command():
    try:
        main()
        return 0
    except (BetaError, GateError, OSError, subprocess.CalledProcessError) as error:
        print("Apple beta: " + str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(command())
