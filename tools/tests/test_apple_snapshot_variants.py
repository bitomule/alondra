#!/usr/bin/env python3
"""Apple test snapshots keep one variant: every reference image is the English light one."""
import os
from pathlib import Path
import unittest

ROOT = Path(os.environ["TEST_SRCDIR"]) / os.environ["TEST_WORKSPACE"]
SNAPSHOT_FOLDERS = [
    "apple/Testing/Snapshots/Tests/__Snapshots__",
    "apple/Testing/MacSnapshots/Tests/__Snapshots__",
    "apple/Mermaid/Snapshots/__Snapshots__",
]
RULE = "test snapshots are recorded only in English, light, at the default text size (`<test>.light.png`)"


def references(root):
    for folder in SNAPSHOT_FOLDERS:
        for image in sorted((root / folder).rglob("*.png")):
            yield image.relative_to(root).as_posix()


def findings(paths):
    return [f"{path}: {RULE}" for path in paths if not path.endswith(".light.png")]


class OneVariant(unittest.TestCase):
    # spec: legacy.apple-test-snapshots/only-light-references
    def test_every_tracked_reference_is_the_english_light_one(self):
        tracked = list(references(ROOT))
        self.assertGreater(len(tracked), 0)
        self.assertEqual(findings(tracked), [])

    # spec: legacy.apple-test-snapshots/other-variant-refused
    def test_a_reference_in_another_variant_is_named_with_the_rule(self):
        for variant in ["dark", "light_es", "dark_es", "ax3", "1"]:
            with self.subTest(variant=variant):
                path = f"apple/Testing/Snapshots/Tests/__Snapshots__/CardTests/test_card.{variant}.png"
                self.assertEqual(findings([path, "apple/Testing/Snapshots/Tests/__Snapshots__/CardTests/test_card.light.png"]), [f"{path}: {RULE}"])
                self.assertIn("only in English, light, at the default text size", findings([path])[0])


if __name__ == "__main__":
    unittest.main()
