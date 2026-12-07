#!/usr/bin/env python3
"""The component generator on example build graphs: it never runs Bazel or git."""
import ast
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
HERE = ROOT / "tools/specs"
spec = importlib.util.spec_from_file_location("spec_components", HERE / "spec_components.py")
generator = importlib.util.module_from_spec(spec)
spec.loader.exec_module(generator)

SETTINGS = '[specs]\nenabled = true\nignore = ["Cargo.lock"]\n\n[decisions]\nenabled = true\ndir = "docs/decisions"\n'
LEGACY = 'id = "legacy"\nowns_rest = true\ndepends_on = []\n'


def hand(id, owns):
    return f'id = "{id}"\nowns = [{", ".join(f"{pattern!r}".replace(chr(39), chr(34)) for pattern in owns)}]\ndepends_on = []\n'


def graph_text(packages, tests):
    """The answers of the three queries for `packages` and `tests`, each test with the labels it reads."""
    edges = "".join(f'  "{test}" -> "{label}"\n' for test, labels in tests.items() for label in labels)
    return {
        "packages": "".join(f"{package}\n" for package in packages),
        "tests": "".join(f"{test}\n" for test in tests),
        "graph": "digraph mygraph {\n  node [shape=box];\n" + edges + "}\n",
    }


class Checkout:
    """A checkout in a temporary folder, with its files, its hand-written boundaries and a build graph."""

    def __init__(self, case, files, boundaries, packages, tests):
        folder = tempfile.TemporaryDirectory()
        case.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.files = sorted(set(files) | {"alondra.toml", "specs/legacy/boundary.toml"} | {f"specs/{id}/boundary.toml" for id in boundaries})
        self.write("alondra.toml", SETTINGS)
        self.write("specs/legacy/boundary.toml", LEGACY)
        for id, text in boundaries.items():
            self.write(f"specs/{id}/boundary.toml", text)
        for path in files:
            self.write(path, f"{path}\n")
        self.answers = graph_text(packages, tests)
        self.runs = []

    def write(self, path, text):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def run(self, command, root):
        self.runs.append(command)
        if command == generator.FILES:
            return "\0".join(self.files) + "\0"
        name = next(name for name, query in generator.QUERIES.items() if query == command)
        return self.answers[name]

    def generate(self):
        with contextlib.redirect_stdout(io.StringIO()):
            code = generator.main(self.root, self.run)
        if code != 0:
            raise AssertionError(f"the generator ended with {code}")
        return self

    def boundary(self, id):
        return tomllib.loads((self.root / f"specs/{id}/boundary.toml").read_text())

    def exists(self, id):
        return (self.root / f"specs/{id}").exists()

    def snapshot(self):
        return {str(path.relative_to(self.root)): path.read_bytes() for path in sorted((self.root / "specs").rglob("*")) if path.is_file()}


def owned(boundary, path):
    return any(generator.matches(pattern, path) for pattern in boundary["owns"])


class OnePerPackage(unittest.TestCase):
    # spec: spec-components.generator/one-component-per-package
    def test_a_package_with_files_in_the_rest_gets_a_component_that_runs_its_tests(self):
        checkout = Checkout(
            self,
            ["BUILD.bazel", "crates/billing/BUILD.bazel", "crates/billing/src/lib.rs"],
            {},
            ["", "crates/billing"],
            {"//crates/billing:billing_test": ["//crates/billing:src/lib.rs"]},
        ).generate()

        boundary = checkout.boundary("pkg-crates-billing")

        self.assertEqual(boundary["id"], "pkg-crates-billing")
        self.assertEqual(boundary["generated"], "make spec-components")
        self.assertEqual(
            boundary["suite"], [{"id": "tests", "run": ["bazelisk", "test", "//crates/billing:all"], "timeout_minutes": 60}]
        )

    # spec: spec-components.generator/owns-its-package-not-its-subpackages
    def test_a_package_owns_its_folders_but_not_its_subpackages(self):
        checkout = Checkout(
            self,
            ["tools/BUILD.bazel", "tools/report.py", "tools/testdata/a.json", "tools/layers/BUILD.bazel"],
            {},
            ["", "tools", "tools/layers"],
            {},
        ).generate()

        tools, layers = checkout.boundary("pkg-tools"), checkout.boundary("pkg-tools-layers")

        self.assertTrue(owned(tools, "tools/report.py"))
        self.assertTrue(owned(tools, "tools/testdata/a.json"))
        self.assertFalse(owned(tools, "tools/layers/BUILD.bazel"))
        self.assertTrue(owned(layers, "tools/layers/BUILD.bazel"))

    # spec: spec-components.generator/owns-files-a-hand-component-owns
    def test_a_package_owns_the_files_a_hand_written_component_also_owns(self):
        card = hand("delivery-card", ["crates/views/src/card.rs"])
        checkout = Checkout(
            self,
            ["crates/views/BUILD.bazel", "crates/views/src/card.rs", "crates/views/src/lib.rs"],
            {"delivery-card": card},
            ["", "crates/views"],
            {},
        ).generate()

        views = checkout.boundary("pkg-crates-views")

        self.assertTrue(owned(views, "crates/views/src/card.rs"))
        self.assertTrue(owned(views, "crates/views/src/lib.rs"))
        self.assertEqual((checkout.root / "specs/delivery-card/boundary.toml").read_text(), card)

    # spec: spec-components.generator/package-owned-by-hand-is-not-generated
    def test_a_package_a_hand_written_component_owns_whole_is_not_generated(self):
        checkout = Checkout(
            self,
            ["crates/ledger/BUILD.bazel", "crates/ledger/src/lib.rs"],
            {"ledger": hand("ledger", ["crates/ledger/**"])},
            ["", "crates/ledger"],
            {"//crates/ledger:ledger_test": ["//crates/ledger:src/lib.rs"]},
        ).generate()

        self.assertFalse(checkout.exists("pkg-crates-ledger"))

    # spec: spec-components.generator/root-package-stays-in-the-rest
    def test_the_root_package_stays_in_the_rest(self):
        checkout = Checkout(
            self,
            ["BUILD.bazel", "Makefile", "docs/guide.md", "crates/billing/BUILD.bazel"],
            {},
            ["", "crates/billing"],
            {"//:root_test": ["//:Makefile"]},
        ).generate()

        written = sorted(path.parent.name for path in (checkout.root / "specs").glob("*/boundary.toml"))
        self.assertEqual(written, ["legacy", "pkg-crates-billing"])
        self.assertIs(checkout.boundary("legacy")["owns_rest"], True)
        for path in ["Makefile", "docs/guide.md"]:
            self.assertFalse(owned(checkout.boundary("pkg-crates-billing"), path), path)

    # spec: spec-components.generator/package-without-tests-has-no-suite
    def test_a_package_without_tests_has_no_suite(self):
        checkout = Checkout(self, ["fixtures/views/BUILD.bazel", "fixtures/views/card.json"], {}, ["", "fixtures/views"], {}).generate()

        self.assertNotIn("suite", checkout.boundary("pkg-fixtures-views"))


class WholeRepository(unittest.TestCase):
    # spec: spec-components.generator/whole-repo-tests-apart
    def test_the_tests_that_read_the_whole_repository_go_in_a_component_of_their_own(self):
        checkout = Checkout(
            self,
            ["BUILD.bazel", "tools/BUILD.bazel", "tools/unit.py", "crates/core/BUILD.bazel", "crates/ledger/BUILD.bazel"],
            {"ledger": hand("ledger", ["crates/ledger/**"])},
            ["", "tools", "crates/core", "crates/ledger"],
            {
                "//tools:unit_test": ["//tools:unit.py", "//crates/core:BUILD.bazel"],
                "//tools:layers_test": ["//:tree", "//crates/core:BUILD.bazel", "//crates/ledger:BUILD.bazel"],
            },
        ).generate()

        tools, whole = checkout.boundary("pkg-tools"), checkout.boundary("pkg-tools-whole-repo")

        self.assertEqual(tools["suite"][0]["run"], ["bazelisk", "test", "--", "//tools:all", "-//tools:layers_test"])
        self.assertEqual(tools["depends_on"], ["pkg-crates-core"])
        self.assertEqual(whole["owns"], tools["owns"])
        self.assertEqual(whole["suite"][0]["run"], ["bazelisk", "test", "//tools:layers_test"])
        self.assertEqual(whole["depends_on"], ["legacy", "ledger", "pkg-crates-core", "pkg-tools"])


class Rerunning(unittest.TestCase):
    # spec: spec-components.generator/gone-packages-are-removed
    def test_the_folder_of_a_package_that_no_longer_exists_is_removed(self):
        billing = hand("billing", ["crates/billing/**"])
        checkout = Checkout(self, ["crates/billing/BUILD.bazel"], {"billing": billing}, ["", "crates/billing"], {})
        checkout.write("specs/pkg-crates-old/boundary.toml", 'id = "pkg-crates-old"\ngenerated = "make spec-components"\nowns = ["crates/old/**"]\n')

        checkout.generate()

        self.assertFalse(checkout.exists("pkg-crates-old"))
        self.assertEqual((checkout.root / "specs/billing/boundary.toml").read_text(), billing)

    # spec: spec-components.generator/same-graph-same-bytes
    def test_running_again_on_the_same_graph_changes_no_byte(self):
        checkout = Checkout(
            self,
            ["tools/BUILD.bazel", "tools/a.py", "tools/layers/BUILD.bazel", "crates/core/BUILD.bazel"],
            {},
            ["", "tools", "tools/layers", "crates/core"],
            {"//tools:a_test": ["//crates/core:BUILD.bazel", "//:BUILD.bazel"], "//tools/layers:b_test": ["//:tree"]},
        ).generate()
        before = checkout.snapshot()

        checkout.generate()

        self.assertEqual(checkout.snapshot(), before)
        self.assertIn("specs/pkg-tools/boundary.toml", before)

    # spec: spec-components.generator/failed-query-writes-nothing
    def test_a_failed_query_ends_with_its_error_and_writes_nothing(self):
        checkout = Checkout(self, ["crates/billing/BUILD.bazel"], {}, ["", "crates/billing"], {})
        checkout.write("specs/pkg-crates-old/boundary.toml", 'id = "pkg-crates-old"\ngenerated = "make spec-components"\nowns = ["crates/old/**"]\n')
        before = checkout.snapshot()

        def failing(command, root):
            raise generator.QueryFailed(command, 2, "ERROR: no such package 'crates/billing'")

        error = io.StringIO()
        with contextlib.redirect_stderr(error), contextlib.redirect_stdout(io.StringIO()):
            code = generator.main(checkout.root, failing)

        self.assertNotEqual(code, 0)
        self.assertIn("ERROR: no such package 'crates/billing'", error.getvalue())
        self.assertEqual(checkout.snapshot(), before)


def imported(path):
    tree = ast.parse(path.read_text())
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            yield from (alias.name.split(".")[0] for alias in node.names)
        elif isinstance(node, ast.ImportFrom):
            yield node.module.split(".")[0]


class Boundary(unittest.TestCase):
    # spec: spec-components.boundary/uses-no-other-component
    def test_the_generator_uses_no_other_component(self):
        boundary = tomllib.loads((ROOT / "specs/spec-components/boundary.toml").read_text())
        self.assertEqual(boundary["owns"], ["tools/specs/**"])
        self.assertEqual(boundary["depends_on"], [])
        self.assertNotIn("crates", (HERE / "BUILD.bazel").read_text())
        sources = sorted(HERE.rglob("*.py"))
        self.assertEqual([path.name for path in sources], ["spec_components.py", "test_spec_components.py"])
        for path in sources:
            outside = sorted(set(imported(path)) - set(sys.stdlib_module_names))
            self.assertEqual(outside, [], path.name)
        self.assertNotIn("crates", " ".join(" ".join(command) for command in [*generator.QUERIES.values(), generator.FILES]))


if __name__ == "__main__":
    unittest.main()
