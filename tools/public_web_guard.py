#!/usr/bin/env python3
"""A change to this public repository never touches `web/`: `web/` is frozen in this repository."""
import os
import subprocess
import sys
from pathlib import Path

PUBLIC_WEB_PREFIX = "web/"
DEFAULT_BASE = "origin/main"


def git(repository, *arguments):
    return subprocess.run(
        ["git", "-C", str(repository), *arguments],
        check=True, capture_output=True, text=True,
    ).stdout


def changed_files(repository, base):
    fork_point = git(repository, "merge-base", base, "HEAD").strip()
    return git(repository, "diff", "--name-only", fork_point).splitlines()


def public_web_changes(files):
    return [name for name in files if name.startswith(PUBLIC_WEB_PREFIX)]


def refusal(files):
    listed = "\n".join(f"  {name}" for name in files)
    return (
        "This change touches web/, which this repository no longer changes.\n"
        "Website changes are made where the task's mission says, never here; remove these files from the change:\n"
        f"{listed}\n"
    )


def main(repository, base):
    offending = public_web_changes(changed_files(repository, base))
    if offending:
        sys.stderr.write(refusal(offending))
        return 1
    return 0


if __name__ == "__main__":
    workspace = Path(os.environ.get("PUBLIC_WEB_GUARD_REPOSITORY", ".")).resolve()
    sys.exit(main(workspace, os.environ.get("PUBLIC_WEB_GUARD_BASE", DEFAULT_BASE)))
