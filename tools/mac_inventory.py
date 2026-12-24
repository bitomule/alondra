#!/usr/bin/env python3
# implements: mac-inventory/inventory
"""The Mac inventory, docs/on-your-mac.md, matches what a program can compare with the code:

(a) every file of the repository it links exists, and no link or text cites a line of one;
(b) every program production Rust code launches with `Command::new("…")`, in a source listed in
    tools/mac_inventory_inputs.txt, is named in the document in backticks;
(c) every production Rust source that runs `Command::new` matches one of the globs of tools/mac_inventory_inputs.txt.

A program or a source that is not part of the inventory is in tools/mac_inventory_exempt.tsv with its
reason; an entry that no longer fails is a failure too."""
import importlib.util
import os
import re
import sys
from pathlib import Path

INVENTORY = "docs/on-your-mac.md"
INPUTS = "tools/mac_inventory_inputs.txt"
EXEMPT = "tools/mac_inventory_exempt.tsv"

LINK = re.compile(r"\]\(([^)\s]+)\)")
LINE_CITATION = re.compile(r"(?<![\w./-])[\w./-]*\w\.(?:rs|ts|swift|sql|py|toml|md|json|sh|mjs|plist|in):\d+(?:-\d+)?|#L\d+")
LAUNCH = re.compile(r"\bCommand::new\s*\(")
LITERAL_LAUNCH = re.compile(r'\bCommand::new\s*\(\s*"([^"\\]+)"')

spec = importlib.util.spec_from_file_location("state_inventory", Path(__file__).resolve().parent / "state_inventory.py")
state = importlib.util.module_from_spec(spec)
spec.loader.exec_module(state)


def inputs(listing):
    globs = [line.strip() for line in listing.splitlines() if line.strip() and not line.startswith("#")]
    if not globs:
        raise SystemExit(f"{INPUTS}: no inputs")
    return globs


def pattern(glob):
    parts = re.split(r"(\*\*/|\*\*|\*)", glob)
    translated = {"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*"}
    return re.compile("".join(translated.get(part, re.escape(part)) for part in parts))


def named_programs(text):
    """The program each backticked span of the document starts with, by its full text and its file name."""
    names = set()
    for span in re.findall(r"`([^`\n]+)`", text):
        first = span.split()[0] if span.split() else ""
        names.update((first, first.rsplit("/", 1)[-1]))
    return names


def check(root):
    root = state.guard.absolute(root)
    text = (root / INVENTORY).read_text()
    patterns = [pattern(glob) for glob in inputs((root / INPUTS).read_text())]
    exempt = {(kind, name): reason for kind, name, reason in state.read_tsv(root / EXEMPT, 3)}
    found, used = [], set()

    for match in LINK.finditer(text):
        target = match.group(1).split("#")[0]
        if not target or re.match(r"[a-z]+:", target):
            continue
        target = re.sub(r":\d+(?:-\d+)?$", "", target)
        if not os.path.exists(os.path.normpath(root / "docs" / target)):
            found.append(f"{INVENTORY}:{state.line_of(text, match.start())}: links {match.group(1)}, which does not exist")
    for match in LINE_CITATION.finditer(text):
        found.append(f"{INVENTORY}:{state.line_of(text, match.start())}: cites a line, {match.group(0)}: name the file alone")

    named = named_programs(text)

    def fail(kind, name, message):
        if (kind, name) in exempt:
            used.add((kind, name))
        else:
            found.append(message)

    for path in state.production_files(root):
        source = path.relative_to(root).as_posix()
        raw = path.read_text()
        code = state.guard.production_code(raw)
        launches = list(LAUNCH.finditer(code))
        if not launches:
            continue
        if not any(p.fullmatch(source) for p in patterns):
            fail("source", source, f"{source}: launches a program and matches no input of mac-inventory")
            continue
        for launch in launches:
            literal = LITERAL_LAUNCH.match(raw, launch.start())
            if literal and literal.group(1) not in named and literal.group(1).rsplit("/", 1)[-1] not in named:
                program = literal.group(1)
                fail("program", program, f"{source}:{state.line_of(raw, launch.start())}: launches {program}, which {INVENTORY} does not name")

    for kind, name in sorted(set(exempt) - used):
        found.append(f"{EXEMPT}: {kind} {name} no longer fails: remove it")
    return found


if __name__ == "__main__":
    found = check(Path(sys.argv[1] if len(sys.argv) > 1 else "."))
    print("\n".join(found))
    sys.exit(1 if found else 0)
