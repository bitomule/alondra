#!/usr/bin/env python3
# implements: outside-world
"""The demo captures never show the name of the Mac that shoots them."""
import importlib.util
import os
from pathlib import Path
import shlex
import stat
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock


def demo_captures():
    """The script, loaded without Pillow: nothing here draws."""
    imaging = types.ModuleType("PIL")
    imaging.Image = imaging.ImageDraw = imaging.ImageFont = None
    path = Path(__file__).resolve().parents[1] / "demo_captures.py"
    spec = importlib.util.spec_from_file_location("demo_captures", path)
    module = importlib.util.module_from_spec(spec)
    with mock.patch.dict(sys.modules, {"PIL": imaging}):
        spec.loader.exec_module(module)
    return module


def first_on_path(program, path):
    """Not `shutil.which`: it asks whether the file may be executed, which the test sandbox denies."""
    return next((found for folder in path.split(os.pathsep) if os.path.isfile(found := os.path.join(folder, program))), None)


class InventedMacTest(unittest.TestCase):
    def test_the_daemon_and_the_tui_are_given_an_invented_mac_name(self):
        script = demo_captures()
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        mac = script.invented_mac(os.path.join(directory.name, "mac"))
        world = Path(directory.name, "lumen")
        (world / "mac-1").mkdir(parents=True)
        (world / "mac-1" / "env").write_text('export ALONDRA_PORT="1"\n')
        with mock.patch.object(script.subprocess, "run") as run:
            sandbox = script.Sandbox([], str(world), 1, mac)
        daemon_path = run.call_args_list[0].kwargs["env"]["PATH"]
        with mock.patch.object(script.Terminal, "tmux") as tmux:
            script.Terminal(sandbox, "en", directory.name)
        command = shlex.split(tmux.call_args.args[-1])
        tui_path = next(word for word in command if word.startswith("PATH="))[len("PATH="):]
        for path in (daemon_path, tui_path):
            scutil = first_on_path("scutil", path)
            self.assertEqual(scutil, os.path.join(mac, "scutil"))
        self.assertTrue(os.stat(scutil).st_mode & stat.S_IXUSR)
        answer = subprocess.run([sys.executable, scutil, "--get", "ComputerName"], capture_output=True, text=True, check=True)
        self.assertEqual(answer.stdout.strip(), script.DEMO_MAC)


if __name__ == "__main__":
    unittest.main()
