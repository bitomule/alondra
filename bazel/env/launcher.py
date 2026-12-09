#!/usr/bin/env python3
# alondra-bazel-env-launcher
"""Runs a pinned developer tool from the Mac's cache of pinned tools, and prepares that cache.

tools/bazel installs this file into ~/.local/bin under the name of each tool bazel/env/pins.json
pins. Run under that name inside a repository that pins the tool, it runs the copy prepared for the
pinned version, or ends at once saying how to prepare it: it never runs Bazel and never a copy found
on PATH. Outside such a repository it runs the next copy of the tool on PATH.

`launcher.py --prepare <root>` (bazel/env/ensure.sh, `make tools`) runs Bazel once when the cache
lacks a version the checkout at <root> pins; `bazel run //bazel/env:store_pinned_tools` then runs
`launcher.py --store <tool> <file>...`, which keeps each built file whose SHA-256 is the pinned one.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

MARKER = b"alondra-bazel-env-launcher"
PINS = "bazel/env/pins.json"
STORE_TARGET = "//bazel/env:store_pinned_tools"


def cache_dir(environ):
    configured = environ.get("ALONDRA_TOOLS_CACHE")
    return Path(configured) if configured else Path(environ["HOME"]) / "Library/Caches/alondra/tools"


def repository_root(start):
    for folder in [start, *start.parents]:
        if (folder / ".git").exists():
            return folder
    return None


def read_pins(root):
    try:
        pins = json.loads((root / PINS).read_text())
    except (OSError, ValueError):
        return {}
    return {tool: pin["sha256"] for tool, pin in pins.items()}


def prepared(cache, tool, sha256):
    return cache / tool / sha256 / tool


def is_runnable(path):
    return path.is_file() and bool(path.stat().st_mode & 0o111)


def is_launcher(path):
    try:
        with open(path, "rb") as file:
            return MARKER in file.read(4096)
    except OSError:
        return False


def next_on_path(tool, environ):
    for folder in environ.get("PATH", "").split(":"):
        candidate = Path(folder) / tool
        if folder and is_runnable(candidate) and not is_launcher(candidate):
            return candidate
    return None


def resolve(tool, cwd, environ):
    """What running `tool` in `cwd` runs: (program, None, 0), or (None, message, exit code)."""
    root = repository_root(cwd)
    pins = read_pins(root) if root else {}
    if tool in pins:
        program = prepared(cache_dir(environ), tool, pins[tool])
        if is_runnable(program):
            return program, None, 0
        message = f'{tool}: the pinned {tool} (sha256 {pins[tool][:12]}) is not prepared on this Mac; run "make tools" in {root}'
        return None, message, 1
    program = next_on_path(tool, environ)
    if program is None:
        return None, f"{tool}: not in a repository that pins it, and no other {tool} on PATH", 127
    return program, None, 0


def missing(root, environ):
    cache = cache_dir(environ)
    return sorted(tool for tool, sha256 in read_pins(root).items() if not is_runnable(prepared(cache, tool, sha256)))


def run_bazel(root, environ):
    bazel = shutil.which("bazelisk", path=environ.get("PATH")) or shutil.which("bazel", path=environ.get("PATH"))
    if bazel is None:
        print("bazel/env: no bazelisk or bazel on PATH to prepare the pinned tools", file=sys.stderr)
        return 1
    # tools/bazel runs the preparation too; the variable stops it from doing so for this build.
    return subprocess.call([bazel, "run", STORE_TARGET], cwd=root, env={**environ, "ALONDRA_BAZEL_ENV_ENSURING": "1"}, stdout=sys.stderr)


def prepare(root, environ, bazel=None):
    """Makes the cache hold every version the checkout at `root` pins; Bazel runs only for one it lacks."""
    lacking = missing(root, environ)
    if not lacking:
        return 0
    print(f"bazel/env: preparing the pinned {', '.join(lacking)} for this Mac (bazel run {STORE_TARGET})", file=sys.stderr)
    code = (bazel or run_bazel)(root, environ)
    if code != 0:
        return code
    still = missing(root, environ)
    if still:
        print(f"bazel/env: {', '.join(still)} still not prepared in {cache_dir(environ)}", file=sys.stderr)
        return 1
    return 0


def sha256_of(path):
    digest = hashlib.sha256()
    with open(path, "rb") as file:
        for chunk in iter(lambda: file.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def store(cache, tool, pinned, built):
    """Keeps `built` as the prepared `tool` when its SHA-256 is `pinned`; 1 and nothing kept otherwise."""
    received = sha256_of(built)
    if received != pinned:
        print(f"bazel/env: the built {tool} has sha256 {received}, not the pinned {pinned}; nothing kept", file=sys.stderr)
        return 1
    target = prepared(cache, tool, pinned)
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=target.parent, prefix=f".{tool}.", delete=False) as copy:
        with open(built, "rb") as source:
            shutil.copyfileobj(source, copy)
    os.chmod(copy.name, 0o755)
    os.replace(copy.name, target)
    return 0


def store_all(root, environ, pairs):
    pins = read_pins(root)
    cache = cache_dir(environ)
    code = 0
    for tool, built in pairs:
        if tool not in pins:
            print(f"bazel/env: {tool} is not pinned in {root / PINS}", file=sys.stderr)
            code = 1
            continue
        code = store(cache, tool, pins[tool], Path(built)) or code
    return code


def main(argv):
    if argv[1:2] == ["--prepare"]:
        return prepare(Path(argv[2]), os.environ)
    if argv[1:2] == ["--store"]:
        rest = argv[2:]
        return store_all(Path(os.environ["BUILD_WORKSPACE_DIRECTORY"]), os.environ, zip(rest[::2], rest[1::2]))
    tool = Path(argv[0]).name
    program, message, code = resolve(tool, Path.cwd(), os.environ)
    if program is None:
        print(message, file=sys.stderr)
        return code
    os.execv(program, [str(program), *argv[1:]])


if __name__ == "__main__":
    sys.exit(main(sys.argv))
