#!/usr/bin/env python3
"""`web/` is frozen in this public repository: its content must stay the one pinned in `web_frozen.sha256`."""
import hashlib
import sys
from pathlib import Path

PINNED = "web_frozen.sha256"
FROZEN = "web"


def digest(frozen):
    tree = hashlib.sha256()
    for path in sorted(p for p in frozen.rglob("*") if p.is_file()):
        tree.update(path.relative_to(frozen).as_posix().encode() + b"\0")
        tree.update(hashlib.sha256(path.read_bytes()).digest())
    return tree.hexdigest()


def refusal():
    return (
        "web/ changed, and this repository no longer changes it.\n"
        "Website changes are made where the task's mission says, never here; restore web/ to what main has.\n"
    )


def main(root, pinned):
    if digest(root / FROZEN) == pinned.read_text().strip():
        return 0
    sys.stderr.write(refusal())
    return 1


if __name__ == "__main__":
    repository = Path(__file__).resolve().parent.parent
    sys.exit(main(repository, repository / "tools" / PINNED))
