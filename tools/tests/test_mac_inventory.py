#!/usr/bin/env python3
"""The Mac inventory matches the code, and the guard names each way of drifting from it."""
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest

path = Path(__file__).resolve().parents[1] / "mac_inventory.py"
spec = importlib.util.spec_from_file_location("mac_inventory", path)
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

INVENTORY = "# Mac\n\nAlondra runs `diskutil mount`. See [disks](../crates/system/src/disk.rs).\n"
BOUNDARY = 'id = "mac-inventory"\nowns = ["docs/on-your-mac.md"]\ninputs = [\n  "crates/system/src/**",\n]\n'
DISK = 'pub fn mount() { Command::new("diskutil"); }\n'


def checkout():
    """The checkout as this test declares it: the `tree` target in its data, read from its runfiles."""
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


class CheckoutTest(unittest.TestCase):
    def test_the_inventory_matches_the_code(self):
        found = guard.check(checkout())
        self.assertEqual(found, [], "\n" + "\n".join(found))


class GuardTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write("docs/on-your-mac.md", INVENTORY)
        self.write("specs/mac-inventory/boundary.toml", BOUNDARY)
        self.write("crates/system/src/disk.rs", DISK)

    def write(self, relative, text):
        target = self.root / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def problems(self):
        return guard.check(self.root)

    # spec: mac-inventory.inventory/every-cited-source-exists
    def test_a_link_to_a_file_that_is_there_passes(self):
        self.assertEqual(self.problems(), [])

    # spec: mac-inventory.inventory/every-cited-source-exists
    def test_a_link_to_a_file_that_is_gone_is_named_at_its_line(self):
        self.write("docs/on-your-mac.md", INVENTORY + "[gone](../crates/system/src/gone.rs)\n")
        self.assertEqual(self.problems(), ["docs/on-your-mac.md:4: links ../crates/system/src/gone.rs, which does not exist"])

    # spec: mac-inventory.inventory/every-cited-source-exists
    def test_a_link_that_cites_a_line_is_named(self):
        self.write("docs/on-your-mac.md", INVENTORY + "[disks](../crates/system/src/disk.rs#L12)\n")
        self.assertEqual(self.problems(), ["docs/on-your-mac.md:4: cites a line, #L12: name the file alone"])

    # spec: mac-inventory.inventory/every-cited-source-exists
    def test_a_link_that_cites_a_line_after_a_colon_is_named(self):
        self.write("docs/on-your-mac.md", INVENTORY + "[disks](../crates/system/src/disk.rs:12)\n")
        self.assertEqual(self.problems(), ["docs/on-your-mac.md:4: cites a line, ../crates/system/src/disk.rs:12: name the file alone"])

    # spec: mac-inventory.inventory/every-launched-program-is-named
    def test_a_program_the_inventory_does_not_name_is_named_with_its_source(self):
        self.write("crates/system/src/disk.rs", DISK + 'pub fn eject() { Command::new("hdiutil"); }\n')
        self.assertEqual(self.problems(), ["crates/system/src/disk.rs:2: launches hdiutil, which docs/on-your-mac.md does not name"])

    # spec: mac-inventory.inventory/every-launched-program-is-named
    def test_a_program_with_its_reason_passes_until_nothing_launches_it(self):
        self.write("crates/system/src/disk.rs", DISK + 'pub fn eject() { Command::new("hdiutil"); }\n')
        self.write("tools/mac_inventory_exempt.tsv", "program\thdiutil\tonly a build runs it\n")
        self.assertEqual(self.problems(), [])
        self.write("crates/system/src/disk.rs", DISK)
        self.assertEqual(self.problems(), ["tools/mac_inventory_exempt.tsv: program hdiutil no longer fails: remove it"])

    # spec: mac-inventory.inventory/every-launched-program-is-named
    def test_a_program_only_a_test_launches_is_left_out(self):
        self.write("crates/system/src/disk.rs", DISK + '#[cfg(test)]\nmod tests {\n    fn f() { Command::new("hdiutil"); }\n}\n')
        self.assertEqual(self.problems(), [])

    # spec: mac-inventory.inventory/inputs-name-every-launching-source
    def test_a_source_that_launches_and_matches_no_input_is_named(self):
        self.write("crates/relay/src/run.rs", DISK)
        self.assertEqual(self.problems(), ["crates/relay/src/run.rs: launches a program and matches no input of mac-inventory"])
        self.write("tools/mac_inventory_exempt.tsv", "source\tcrates/relay/src/run.rs\truns on the server\n")
        self.assertEqual(self.problems(), [])


if __name__ == "__main__":
    unittest.main()
