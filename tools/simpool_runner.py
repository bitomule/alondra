#!/usr/bin/env python3
"""Every iOS test runs on a simpool runner. Any other runner, rules_apple's default included, creates
simulators that nothing leases or reclaims when a run is cut short.

BUILD and .bzl files parse as Python, so this reads the source and needs no Bazel server. A runner
it cannot read (computed, or forwarded by a macro) fails too."""
import argparse
import ast
from pathlib import Path

from test_limits import build_files, called_name, keyword

SIMPOOL_RULE = "simpool_ios_test_runner"
SIMPOOL_FILE = "@simpool//:simpool_ios_test_runner.bzl"
TEST_RULES = {"ios_unit_test": "runner", "ios_ui_test": "runner",
              "ios_unit_test_suite": "runners", "ios_ui_test_suite": "runners"}


def loaded_names(tree):
    """Local name -> (file, loaded name) for every `load` of a file."""
    names = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and called_name(node) == "load" and node.args:
            source, *symbols = [ast.literal_eval(a) for a in node.args]
            names.update({symbol: (source, symbol) for symbol in symbols})
            names.update({k.arg: (source, ast.literal_eval(k.value)) for k in node.keywords})
    return names


def absolute(label, package):
    if label.startswith("//"):
        return label if ":" in label else f"{label}:{label.rsplit('/', 1)[-1]}"
    return f"//{package}:{label.removeprefix(':')}"


def problems(root):
    root = Path(root)
    parsed = []
    for path in sorted(build_files(root)):
        package = path.parent.relative_to(root).as_posix()
        package = "" if package == "." else package
        parsed.append((path.relative_to(root).as_posix(), package, ast.parse(path.read_text())))

    runners = set()
    for _, package, tree in parsed:
        names = loaded_names(tree)
        for node in ast.walk(tree):
            if isinstance(node, ast.Call) and names.get(called_name(node)) == (SIMPOOL_FILE, SIMPOOL_RULE):
                runners.add(absolute(keyword(node, "name"), package))

    found = []
    for file, package, tree in parsed:
        names = loaded_names(tree)
        rules = {name: name for name in TEST_RULES}
        rules.update({local: loaded for local, (_, loaded) in names.items() if loaded in TEST_RULES})
        called = set()
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call) or called_name(node) not in rules:
                continue
            called.add(node.func)
            attribute = TEST_RULES[rules[called_name(node)]]
            value = keyword(node, attribute)
            labels = value if attribute == "runners" else [value]
            if not (isinstance(labels, list) and labels
                    and all(isinstance(item, str) and item != "<computed>"
                            and absolute(item, package) in runners for item in labels)):
                found.append(f"{file}:{node.lineno}: {rules[called_name(node)]} needs `{attribute}` "
                             f"set to a {SIMPOOL_RULE} target, not {value!r}")
        for node in ast.walk(tree):
            if isinstance(node, ast.Name) and node.id in rules and node not in called:
                found.append(f"{file}:{node.lineno}: {rules[node.id]} is passed around instead of called, "
                             "so its runner cannot be checked")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", default=".")
    found = problems(parser.parse_args().root)
    print("\n".join(found) or "every iOS test runs on a simpool runner")
    return 1 if found else 0


if __name__ == "__main__":
    raise SystemExit(main())
