#!/usr/bin/env python3
"""Claude Code hooks that keep cargo builds out of a checkout of this repository.

`before` reads a PreToolUse event and denies a cargo command that compiles. `after` reads a
PostToolUse event and removes a cargo `target` folder git does not track beside a tracked
`Cargo.toml`, telling the agent how much space it freed.
"""
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

COMPILING = {
    "build", "b", "check", "c", "test", "t", "run", "r", "clippy", "bench", "doc", "d",
    "rustc", "rustdoc", "install", "fix", "nextest", "llvm-cov", "miri",
}
OPTIONS_WITH_VALUE = {"--color", "--config", "-Z", "-C", "--manifest-path", "--target-dir"}
WRAPPERS = {"env", "time", "nice", "command", "exec", "nohup"}
SEPARATORS = {";", "&&", "||", "|", "&", "(", ")", "\n"}

REFUSAL = (
    "Cargo does not build in this repository: it builds and tests only with Bazel, and a cargo "
    "`target` folder takes gigabytes of the checkout. Use `bazelisk build //crates/<crate>:<target>` "
    "to build and `bazelisk test //crates/<crate>:<target>` to test (AGENTS.md, Build and test)."
)


def simple_commands(command):
    lexer = shlex.shlex(command.replace("\n", " ; "), posix=True, punctuation_chars=";&|()")
    lexer.whitespace_split = True
    words = []
    try:
        for token in lexer:
            if token in SEPARATORS or set(token) <= set(";&|()"):
                if words:
                    yield words
                words = []
            else:
                words.append(token)
    except ValueError:
        words = command.split()
    if words:
        yield words


def cargo_subcommand(words):
    rest = list(words)
    while rest and ("=" in rest[0] and not rest[0].startswith("-") or rest[0] in WRAPPERS):
        rest.pop(0)
    if not rest or Path(rest[0]).name != "cargo":
        return None
    rest.pop(0)
    while rest:
        word = rest.pop(0)
        if word.startswith("+"):
            continue
        if word in OPTIONS_WITH_VALUE:
            rest[:1] = []
            continue
        if word.startswith("-"):
            continue
        return word
    return None


def compiles(command):
    return any(cargo_subcommand(words) in COMPILING for words in simple_commands(command))


def before(event):
    if event.get("tool_name") != "Bash":
        return None
    if not compiles(event.get("tool_input", {}).get("command", "")):
        return None
    return {"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": REFUSAL}}


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, check=False).stdout


def stray_targets(root):
    manifests = git(root, "ls-files", "-z", "--", "Cargo.toml", "*/Cargo.toml").split(b"\0")
    for manifest in filter(None, manifests):
        target = root / os.fsdecode(manifest).rpartition("/")[0] / "target"
        if target.is_dir() and not target.is_symlink() and not git(root, "ls-files", "--", str(target)).strip():
            yield target


def size_of(folder):
    total = 0
    for parent, _, files in os.walk(folder):
        for name in files:
            try:
                total += os.lstat(os.path.join(parent, name)).st_blocks * 512
            except OSError:
                pass
    return total


def readable(size):
    return f"{size / 1e9:.1f} GB" if size >= 1e8 else f"{size / 1e6:.0f} MB"


def after(event):
    start = os.environ.get("CLAUDE_PROJECT_DIR") or event.get("cwd") or os.getcwd()
    top = git(start, "rev-parse", "--show-toplevel").strip()
    if not top:
        return None
    removed = []
    for target in stray_targets(Path(os.fsdecode(top))):
        size = size_of(target)
        shutil.rmtree(target, ignore_errors=True)
        removed.append(f"{target} ({readable(size)})")
    if not removed:
        return None
    return {
        "decision": "block",
        "reason": "Removed a cargo `target` folder: " + ", ".join(removed) + ". This repository builds only with "
        "Bazel: use `bazelisk build //crates/<crate>:<target>` or `bazelisk test`, never cargo.",
    }


def main():
    event = json.load(sys.stdin)
    reply = {"before": before, "after": after}[sys.argv[1]](event)
    if reply:
        json.dump(reply, sys.stdout)


if __name__ == "__main__":
    main()
