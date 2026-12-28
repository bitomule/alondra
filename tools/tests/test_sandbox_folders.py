#!/usr/bin/env python3
# implements: outside-world
"""A sandbox's folder and the homes of its Macs have no link in their path, also when the temporary
folder does: under the test wrapper it is reached through /tmp, and the Seatbelt profile of the SDK
host refuses that."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

script = Path(__file__).resolve().parents[1] / "e2e-sandbox.sh"

# Runs the real script up to its first copy, once it chose its folders, with stand-ins for the programs it calls.
RUN = """
curl() { return 1; }
nc() { return 1; }
grep() { return 1; }
mkdir() { "$PYTHON" -c 'import os, sys; [os.makedirs(path, exist_ok=True) for path in sys.argv[2:]]' "$@"; }
mktemp() { printf '%s\\n' "${2%XXXXXX}made"; }
cp() { printf '%s\\n%s\\n' "$dir" "$short"; trap - EXIT; exit 0; }
script=$1; shift
. "$script"
"""


class SandboxFoldersTest(unittest.TestCase):
    def test_its_folders_are_real_when_the_temporary_folder_is_a_link(self):
        with tempfile.TemporaryDirectory() as owner:
            root = Path(owner).resolve()
            made = root / "real" / "asb.made"
            made.mkdir(parents=True)
            (root / "link").symlink_to(root / "real")
            sandbox = root / "real" / "sandbox"
            environment = dict(os.environ, ALONDRA_SHORT_TMPDIR=str(root / "link"), SANDBOX_DIR=str(root / "link" / "sandbox"), PYTHON=sys.executable,
                               SANDBOX_PORT="48530", MACS="1", FAKES="0", SDK="0")
            for name in ("SDK_NODE", "SDK_HOST", "SDK_ARCHIVE", "NEW_MAC"):
                environment.pop(name, None)
            result = subprocess.run(["/bin/bash", "-c", RUN, str(script), str(script), "daemon", "cli", "relay", "tool"],
                                    env=environment, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.splitlines(), [str(sandbox), str(made)])


if __name__ == "__main__":
    unittest.main()
