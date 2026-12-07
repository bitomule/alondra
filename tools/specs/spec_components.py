#!/usr/bin/env python3
"""Writes one generated component of the specs per Bazel package, from the graph Bazel reports.

Run it as `make spec-components` from the root of the checkout. It asks Bazel for its packages, its
tests and what each test reads, asks git for the listed files, reads the boundaries written by hand
and the settings in `alondra.toml`, and writes `specs/pkg-<package>/boundary.toml` for every package
but the root with a file no hand-written component owns.
"""
from dataclasses import dataclass, field
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

COMMAND = "make spec-components"
PREFIX = "pkg-"
WHOLE_REPO = "-whole-repo"
WHOLE_REPO_TARGET = "//:tree"
SUITE = "tests"
TIMEOUT_MINUTES = 60
BOUNDARY = "boundary.toml"
SETTINGS = "alondra.toml"
NOT_MANUAL = 'tests(//...) except attr(tags, "\\bmanual\\b", tests(//...))'
QUERIES = {
    "packages": ["bazelisk", "query", "//...", "--output=package"],
    "tests": ["bazelisk", "query", NOT_MANUAL, "--output=label"],
    "graph": ["bazelisk", "query", f"deps({NOT_MANUAL})", "--output=graph", "--nograph:factored"],
}
FILES = ["git", "ls-files", "-z"]
EDGE = re.compile(r'^\s*"([^"]+)"\s*->\s*"([^"]+)"')


class QueryFailed(Exception):
    def __init__(self, command, code, error):
        super().__init__(f"{' '.join(command)} ended with {code}:\n{error}")


@dataclass
class Graph:
    """The packages of the build ("" is the root) and, for each test that runs, the labels it reads."""

    packages: list
    tests: dict


@dataclass
class Settings:
    specs: str = "specs"
    folders: list = field(default_factory=list)
    ignore: list = field(default_factory=list)


@dataclass
class Hand:
    id: str
    owns: list
    owns_rest: bool


def without_comment(line):
    quoted, escaped = False, False
    for index, char in enumerate(line):
        if escaped:
            escaped = False
        elif char == "\\" and quoted:
            escaped = True
        elif char == '"':
            quoted = not quoted
        elif char == "#" and not quoted:
            return line[:index]
    return line


def toml_value(text):
    return json.loads(re.sub(r",\s*\]$", "]", text))


def read_toml(text):
    """The TOML boundaries and `alondra.toml` use: tables, arrays of tables, and keys whose values are
    strings, booleans, integers or arrays of strings. The tests run on a Python without `tomllib`."""
    root = current = {}
    lines = iter(text.splitlines())
    for raw in lines:
        line = without_comment(raw).strip()
        if not line:
            continue
        if line.startswith("[["):
            current = {}
            root.setdefault(line[2:-2].strip(), []).append(current)
            continue
        if line.startswith("["):
            current = root.setdefault(line[1:-1].strip(), {})
            continue
        key, value = (part.strip() for part in line.split("=", 1))
        while True:
            try:
                current[key] = toml_value(value)
                break
            except json.JSONDecodeError:
                value += " " + without_comment(next(lines)).strip()
    return root


def pattern_regex(pattern):
    parts = pattern.split("/")
    out = ""
    for index, part in enumerate(parts):
        last = index == len(parts) - 1
        if part == "**":
            out += "[^/]+(?:/[^/]+)*" if last else "(?:[^/]+/)*"
            continue
        out += "".join("[^/]*" if char == "*" else re.escape(char) for char in part)
        if not last:
            out += "/"
    return re.compile(out + r"\Z")


def matches(pattern, path):
    if "*" not in pattern:
        return pattern == path
    return pattern_regex(pattern).match(path) is not None


def package_label(label):
    for prefix in ("@@//", "@//", "//"):
        if label.startswith(prefix):
            return label[len(prefix) :].split(":", 1)[0]
    return None


def package_of(path, packages):
    folder = path.rsplit("/", 1)[0] if "/" in path else ""
    while True:
        if folder in packages:
            return folder
        if not folder:
            return ""
        folder = folder.rsplit("/", 1)[0] if "/" in folder else ""


def component_id(package):
    return PREFIX + "-".join(segment.lstrip(".") for segment in package.split("/"))


def is_spec_file(settings, path):
    return path == SETTINGS or any(path.startswith(folder + "/") for folder in [settings.specs, *settings.folders])


def in_rest(settings, hands, path):
    if is_spec_file(settings, path) or any(matches(pattern, path) for pattern in settings.ignore):
        return False
    return not any(matches(pattern, path) for hand in hands if not hand.owns_rest for pattern in hand.owns)


def owns_patterns(folder, files, packages):
    """Patterns matching every listed file below `folder` that no package below it holds."""
    direct = any("/" not in path[len(folder) + 1 :] for path in files)
    patterns = [f"{folder}/*"] if direct else []
    children = sorted({path[len(folder) + 1 :].split("/", 1)[0] for path in files if "/" in path[len(folder) + 1 :]})
    for child in children:
        below = f"{folder}/{child}"
        if below in packages:
            continue
        inside = [path for path in files if path.startswith(below + "/")]
        if any(package.startswith(below + "/") for package in packages):
            patterns += owns_patterns(below, inside, packages)
        else:
            patterns.append(f"{below}/**")
    return patterns


def package_patterns(package, files, packages):
    inside = [path for path in files if path.startswith(package + "/")]
    if not any(other.startswith(package + "/") for other in packages):
        return [f"{package}/**"]
    return owns_patterns(package, inside, packages)


def toml_list(values):
    if len(values) <= 1:
        return "[" + ", ".join(f'"{value}"' for value in values) + "]"
    return "[\n" + "".join(f'  "{value}",\n' for value in values) + "]"


def boundary_text(id, owns, inputs, depends_on, run):
    lines = [f'id = "{id}"', f'generated = "{COMMAND}"', f"owns = {toml_list(owns)}"]
    if inputs:
        lines.append(f"inputs = {toml_list(inputs)}")
    lines.append(f"depends_on = {toml_list(depends_on)}")
    if run:
        lines += ["", "[[suite]]", f'id = "{SUITE}"', f"run = {toml_list(run)}", f"timeout_minutes = {TIMEOUT_MINUTES}"]
    return "\n".join(lines) + "\n"


def suite_run(package, tests, whole_repo):
    """`bazelisk test` of the package's `:all`, leaving out the tests that read the whole repository."""
    if not tests:
        return []
    left_out = [f"-{test}" for test in sorted(whole_repo)]
    return ["bazelisk", "test", *(["--"] if left_out else []), f"//{package}:all", *left_out]


def generate(graph, files, hands, settings):
    """The text of every generated boundary, by its path from the root."""
    packages = set(graph.packages)
    rest_owner = next((hand.id for hand in hands if hand.owns_rest), None)
    files_of = {}
    for path in files:
        files_of.setdefault(package_of(path, packages), []).append(path)
    generated = sorted(
        package
        for package in packages
        if package and any(in_rest(settings, hands, path) for path in files_of.get(package, []))
    )
    owners_of = {
        package: sorted({hand.id for hand in hands if not hand.owns_rest for path in paths for pattern in hand.owns if matches(pattern, path)})
        for package, paths in files_of.items()
        if package and package not in generated
    }
    patterns_of = {package: package_patterns(package, files_of.get(package, []), packages) for package in generated}

    tests_of, whole_repo_of, reads = {}, {}, {}
    for test, labels in graph.tests.items():
        package = package_label(test)
        if package not in patterns_of:
            continue
        if WHOLE_REPO_TARGET in labels:
            whole_repo_of.setdefault(package, set()).add(test)
            continue
        tests_of.setdefault(package, set()).add(test)
        read = {package_label(label) for label in labels} - {None, package}
        reads.setdefault(package, set()).update(read & packages)

    hand_ids = {hand.id for hand in hands}

    def dependencies(package):
        """The rest owner first, then the components written by hand that own what the tests read."""
        found = set()
        for read in reads.get(package, ()):
            if read == "":
                found.update([rest_owner] if rest_owner else [])
            elif read not in patterns_of:
                found.update(owners_of.get(read, []))
        return sorted(found, key=lambda id: (id != rest_owner, id))

    def inputs(package):
        read = sorted((other for other in reads.get(package, ()) if other in patterns_of), key=component_id)
        return [pattern for other in read for pattern in patterns_of[other]]

    out, whole = {}, []
    for package in generated:
        id = component_id(package)
        owns = patterns_of[package]
        run = suite_run(package, tests_of.get(package), whole_repo_of.get(package, ()))
        out[f"{settings.specs}/{id}/{BOUNDARY}"] = boundary_text(id, owns, inputs(package), dependencies(package), run)
        if whole_repo_of.get(package):
            whole.append((id + WHOLE_REPO, owns, ["bazelisk", "test", *sorted(whole_repo_of[package])]))
    plain = sorted(hand_ids | {component_id(package) for package in generated}, key=lambda id: (id != rest_owner, id not in hand_ids, id))
    for id, owns, run in whole:
        out[f"{settings.specs}/{id}/{BOUNDARY}"] = boundary_text(id, owns, [], plain, run)
    return out


def parse_graph(packages_text, tests_text, graph_text):
    edges = {}
    for line in graph_text.splitlines():
        found = EDGE.match(line)
        if found:
            edges.setdefault(found.group(1), set()).add(found.group(2))
    tests = {}
    for test in sorted({line.strip() for line in tests_text.splitlines() if line.strip()}):
        seen, stack = set(), [test]
        while stack:
            for target in edges.get(stack.pop(), ()):
                if target not in seen:
                    seen.add(target)
                    stack.append(target)
        tests[test] = {label for label in seen if package_label(label) is not None}
    packages = sorted({line.strip() for line in packages_text.splitlines()} | {""})
    return Graph(packages=packages, tests=tests)


def read_settings(root):
    path = root / SETTINGS
    raw = read_toml(path.read_text()) if path.exists() else {}
    specs = raw.get("specs", {})
    folders = [
        raw.get(table, {}).get("dir", default).rstrip("/")
        for table, default in (("decisions", "docs/decisions"), ("reference", "docs/reference"))
        if raw.get(table, {}).get("enabled", False)
    ]
    return Settings(specs=specs.get("dir", "specs").rstrip("/"), folders=folders, ignore=list(specs.get("ignore", [])))


def read_boundaries(root, settings):
    """The boundaries this command did not write, and the folders of those it wrote."""
    hands, written = [], []
    for path in sorted((root / settings.specs).glob(f"*/{BOUNDARY}")):
        raw = read_toml(path.read_text())
        if raw.get("generated") == COMMAND:
            written.append(path.parent)
        else:
            hands.append(Hand(id=path.parent.name, owns=list(raw.get("owns", [])), owns_rest=raw.get("owns_rest", False) is True))
    return hands, written


def write(root, settings, out, written):
    for folder in written:
        if f"{settings.specs}/{folder.name}/{BOUNDARY}" not in out:
            shutil.rmtree(folder)
    for relative, text in sorted(out.items()):
        path = root / relative
        if path.exists() and path.read_text() == text:
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


def run_command(command, root):
    done = subprocess.run(command, cwd=root, capture_output=True, text=True)
    if done.returncode != 0:
        raise QueryFailed(command, done.returncode, done.stderr)
    return done.stdout


def main(root, run=run_command):
    try:
        answers = {name: run(command, root) for name, command in QUERIES.items()}
        listed = [path for path in run(FILES, root).split("\0") if path]
    except QueryFailed as failure:
        print(failure, file=sys.stderr)
        return 1
    settings = read_settings(root)
    hands, written = read_boundaries(root, settings)
    graph = parse_graph(answers["packages"], answers["tests"], answers["graph"])
    out = generate(graph, listed, hands, settings)
    write(root, settings, out, written)
    print(f"{len(out)} generated components in {settings.specs}/")
    return 0


if __name__ == "__main__":
    sys.exit(main(Path.cwd()))
