#!/usr/bin/env python3
"""`AGENTS.md` loads by itself; the files of `docs/agents/` load only through its index."""
import os
from pathlib import Path
import re
import unittest

LINK = re.compile(r"\]\((docs/agents/[^)#]+)\)")


def checkout():
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


def index_section(agents):
    start = agents.index("## When to read what")
    end = agents.find("\n## ", start + 1)
    return agents[start:end if end != -1 else None]


def index_problems(root):
    index = index_section((root / "AGENTS.md").read_text())
    linked = set(LINK.findall(index))
    present = {f"docs/agents/{path.name}" for path in (root / "docs/agents").glob("*.md")}
    return {
        "missing from the index": sorted(present - linked),
        "linked but absent": sorted(linked - present),
    }


class AgentsIndexTest(unittest.TestCase):
    def test_every_file_of_docs_agents_is_in_the_index_and_every_link_exists(self):
        self.assertEqual(
            index_problems(checkout()),
            {"missing from the index": [], "linked but absent": []},
            "a rule in docs/agents/ that the index of AGENTS.md does not name is never read",
        )


if __name__ == "__main__":
    unittest.main()
