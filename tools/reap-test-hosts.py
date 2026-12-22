#!/usr/bin/env python3
# implements: outside-world
"""Ends the Alondra hosts that cut tests left running, and the sandboxes left behind.

Only a host no process owns any more (parent 1), leading its own group, whose binary a test ran:
from a Bazel output base, or the copy a test made in its temporary folder. A production host and the
children of a daemon never match. Ends each with its whole group, then removes its fixture folder.

A sandbox (`tools/e2e-sandbox.sh`, `tests/sandbox/sdk_journey.sh`) keeps its sockets and homes in a
folder `asb.*` or `alondra-sdk.*` of /private/tmp. One is left behind when the sandbox folder it
names in its `sandbox` file is gone, or when it is more than a day old. Every process whose working
folder, input or output is inside it ends, with its group when it leads one, and the folder goes.
"""
import argparse
from dataclasses import dataclass
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import time

BAZEL_HOST = re.compile(r'/[0-9a-f]{32}/execroot/[^/]+/bazel-out/[^/]+/bin/agent-host/alondra-(codex-)?host$')
TEST_COPY = re.compile(r'/private/tmp/bt\.[^/]+/at-[^/]+/work/alondra-host-before$')
FIXTURE_FOLDER = re.compile(r'(/private/tmp/as-[^/]+)/work/h/[^/]+$')
SANDBOXES = Path('/private/tmp')
SANDBOX_NAME = re.compile(r'(asb|alondra-sdk)\.[^/]+')
OLD = 24 * 3600


@dataclass(frozen=True)
class Process:
    pid: int
    parent: int
    group: int
    binary: str


def table():
    listing = subprocess.run(['/bin/ps', '-axo', 'pid=,ppid=,pgid=,comm='], capture_output=True, text=True, check=True).stdout
    processes = []
    for line in listing.splitlines():
        pid, parent, group, binary = line.split(None, 3)
        processes.append(Process(int(pid), int(parent), int(group), binary))
    return processes


def left_by_tests(processes):
    return [process for process in processes if process.parent == 1 and process.group == process.pid
            and (BAZEL_HOST.search(process.binary) or TEST_COPY.fullmatch(process.binary))]


def fixture_folder(pid):
    listing = subprocess.run(['/usr/sbin/lsof', '-a', '-p', str(pid), '-d', 'cwd', '-Fn'], capture_output=True, text=True).stdout
    for line in listing.splitlines():
        match = FIXTURE_FOLDER.fullmatch(line[1:])
        if line.startswith('n') and match:
            return Path(match.group(1))
    return None


def end(hosts, current=table):
    """Ends those that still are what they were when listed; a pid can have gone to another process."""
    ended, folders = 0, set()
    still = {process.pid: process for process in left_by_tests(current())}
    for host in hosts:
        if still.get(host.pid) != host:
            continue
        folder = fixture_folder(host.pid)
        os.killpg(host.pid, signal.SIGKILL)
        ended += 1
        if folder:
            folders.add(folder)
    for folder in folders:
        shutil.rmtree(folder, ignore_errors=True)
    return ended, len(folders)


def left_sandboxes(root=SANDBOXES, now=None):
    """The sandbox folders of `root` left behind."""
    now = time.time() if now is None else now
    left = []
    for folder in sorted(root.iterdir()) if root.is_dir() else []:
        if not folder.is_dir() or folder.is_symlink() or not SANDBOX_NAME.fullmatch(folder.name):
            continue
        named = folder / 'sandbox'
        gone = named.is_file() and not Path(named.read_text().strip()).is_dir()
        if gone or now - folder.stat().st_mtime > OLD:
            left.append(folder.resolve())
    return left


def holders(folders):
    """For each of `folders`, the processes of this user whose working folder, input or output is in it."""
    listing = subprocess.run(['/usr/sbin/lsof', '-a', '-u', str(os.getuid()), '-d', 'cwd,0,1', '-Fpn'], capture_output=True, text=True).stdout
    held, pid = {folder: set() for folder in folders}, None
    for line in listing.splitlines():
        if line.startswith('p'):
            pid = int(line[1:])
        elif line.startswith('n') and pid is not None:
            for folder in folders:
                if line[1:] == str(folder) or line[1:].startswith(f'{folder}/'):
                    held[folder].add(pid)
    return held


def end_sandboxes(held, current=table):
    """Ends what runs in each left sandbox and removes it."""
    groups = {process.pid: process.group for process in current()}
    ended = 0
    for folder, pids in held.items():
        for pid in sorted(pids):
            if pid not in groups or pid == os.getpid():
                continue
            try:
                if groups[pid] == pid:
                    os.killpg(pid, signal.SIGKILL)
                else:
                    os.kill(pid, signal.SIGKILL)
                ended += 1
            except ProcessLookupError:
                pass
        shutil.rmtree(folder, ignore_errors=True)
    return ended, len(held)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--dry-run', action='store_true', help='List the hosts and end nothing')
    arguments = parser.parse_args()
    hosts = left_by_tests(table())
    sandboxes = holders(left_sandboxes())
    if arguments.dry_run:
        for host in hosts:
            print(f'{host.pid} {host.binary}')
        for folder, pids in sandboxes.items():
            print(f'{folder}: {" ".join(map(str, sorted(pids))) or "nothing runs"}')
        print(f'{len(hosts)} hosts left by tests, {len(sandboxes)} sandboxes left behind')
        return
    ended, folders = end(hosts)
    print(f'Ended {ended} of {len(hosts)} hosts left by tests and removed {folders} fixture folders')
    ended, folders = end_sandboxes(sandboxes)
    print(f'Ended {ended} processes of {folders} sandboxes left behind and removed them')


if __name__ == '__main__':
    main()
