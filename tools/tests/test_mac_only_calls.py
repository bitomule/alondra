#!/usr/bin/env python3
# implements: ci
"""A call only macOS has lives in a piece split by system, so every test still compiles on Linux: a
file named `macos.rs` or `*_macos.rs`, or an item under `#[cfg(target_os = "macos")]`."""
import os
import re
import tempfile
import unittest
from pathlib import Path

MAC_ONLY = re.compile(
    r"\blibc::(?:proc_\w+|PROC_\w+|PROX_\w+|kqueue|kevent|EV_\w+|EVFILT_\w+|NOTE_\w+|mach_\w+|HOST_VM\w*|"
    r"host_statistics64|vm_statistics64|KERN_\w+|CTL_KERN|sysctl|sysctlbyname|xsw_usage|LOCAL_PEERPID|"
    r"SOL_LOCAL|rusage_info\w*|RUSAGE_INFO_\w+|malloc_zone\w*|malloc_statistics_t|copyfile\w*|COPYFILE_\w+|"
    r"clonefile|renamex_np|renameatx_np|RENAME_EXCL|RENAME_SWAP|getattrlist|attrlist|FSOPT_\w+|ATTR_\w+|"
    r"MNT_\w+|_CS_DARWIN_\w+|arc4random\w*|__error|SZOMB|vnode_info\w*)\b"
    r"|\bstd::os::(?:macos|darwin)\b"
)
ROOTS = ("crates", "deploy", "tools", "tests")
# Comments, strings and characters, whose braces and names are not code.
NOT_CODE = re.compile(r'//[^\n]*|/\*.*?\*/|b?r(#*)".*?"\1|b?"(?:\\.|[^"\\])*"|b?\'(?:\\.|[^\'\\\n])\'', re.S)
GATE = re.compile(r'#(!?)\[cfg\((?:all\()?[^\]\n]*?target_os\s*=\s*"macos"[^\]\n]*\]')


def blank(match):
    return re.sub(r"[^\n]", " ", match.group())


def item_end(code, start):
    """Where the item or statement that begins at `start` ends."""
    depth = 0
    for at in range(start, len(code)):
        character = code[at]
        if character in "([{":
            depth += 1
        elif character in ")]}":
            depth -= 1
            if depth < 0 or (depth == 0 and character == "}"):
                return at + 1
        elif character == ";" and depth == 0:
            return at + 1
    return len(code)


def ungated(source):
    """The line numbers of the calls only macOS has that no gate covers."""
    code = NOT_CODE.sub(blank, source)
    for gate in GATE.finditer(source):
        if "not(" in gate.group() or not code.startswith("#", gate.start()):
            continue
        end = len(code) if gate.group(1) else item_end(code, gate.end())
        code = code[:gate.end()] + re.sub(r"[^\n]", " ", code[gate.end():end]) + code[end:]
    return [code.count("\n", 0, call.start()) + 1 for call in MAC_ONLY.finditer(code)]


def report(root):
    found = []
    for top in ROOTS:
        for folder, _, names in os.walk(Path(root) / top, followlinks=True):
            for name in names:
                if not name.endswith(".rs") or name == "macos.rs" or name.endswith("_macos.rs"):
                    continue
                path = Path(folder) / name
                found += [f"{path.relative_to(root)}:{line}" for line in ungated(path.read_text())]
    return sorted(found)


def checkout():
    runfiles = os.environ.get("TEST_SRCDIR")
    if runfiles:
        return Path(runfiles) / os.environ.get("TEST_WORKSPACE", "_main")
    return Path(__file__).resolve().parents[2]


class MacOnlyCallsTest(unittest.TestCase):
    def test_no_call_only_macos_has_is_outside_a_piece_split_by_system(self):
        self.assertTrue((checkout() / "crates/process-group/src/macos.rs").is_file(), "the sources are there to read")
        self.assertEqual(report(checkout()), [], "move each call to a macos.rs file or gate it with cfg")

    def test_a_new_call_is_found_and_a_gated_one_is_not(self):
        source = "\n".join([
            "fn a() { unsafe { libc::kqueue() }; }",
            '#[cfg(target_os = "macos")]',
            'fn b() { let _ = "}"; unsafe { libc::kqueue() }; }',
            '#[cfg(not(target_os = "macos"))]',
            "fn c() { unsafe { libc::proc_pidpath(0, p, 0) }; }",
            '#[cfg(all(test, target_os = "macos"))]',
            "const D: i32 = libc::NOTE_EXIT;",
            "// libc::kevent in a comment",
            "const E: i32 = libc::SOL_LOCAL;",
        ])
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root) / "crates/a/src"
            folder.mkdir(parents=True)
            (folder / "lib.rs").write_text(source)
            (folder / "watch_macos.rs").write_text(source)
            self.assertEqual(report(root), ["crates/a/src/lib.rs:1", "crates/a/src/lib.rs:5", "crates/a/src/lib.rs:9"])


if __name__ == "__main__":
    unittest.main()
