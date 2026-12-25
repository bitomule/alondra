# Changing and refactoring code

Read this before you write, change or refactor code of this repository. The core rules are in
[`AGENTS.md`](../../AGENTS.md).

## Code

- UI and code strings in English; Spanish through the existing `tr!()` and `.xcstrings`.
- Alondra is general: no maintainer-specific defaults in built-ins.
- No comments that restate the code.
- No version in the name of a new type, module, file or function. Values on the wire or on disk
  keep their bytes, held in a constant whose name carries no version.
- Control decisions never read prose. A branch that changes state or behavior decides on a type:
  an exit status, `io::ErrorKind`, an HTTP status, a documented JSON field or an Alondra error type.
  It never decides on the text of an error, a process's output or what a model wrote.
- Stored formats must decode old data: serde defaults on new fields, additive enums.
- A new screen reads the committed read index (`docs/architecture/read-side.md`); it never walks
  tasks, nodes or cards inside a view.
- `python3 tools/public_surface.py crates/<crate>/src` prints a crate's public surface; a changed
  snapshot under `specs/` is a boundary change, not a detail.

## Incremental compiles

The libraries and binaries of this repository compile incrementally (`bazel/rules/rust.bzl`): an edit
recompiles only what it changed in each crate it reaches. Declare them with that file's
`rust_library` and `rust_binary` (or a layer macro), never rules_rust's: their compiles carry
`no-cache`, so an incremental rlib never reaches the disk or remote cache
(`//tools/layers:crate_layers_test` fails on one declared otherwise). The test crates that recompile
a large library on every domain edit are declared with `incremental_rust_test`
(`bazel/rules/rust_test.bzl`), each with a `compiles_incrementally_test`; other test crates and
third-party crates compile from scratch and stay cached. The state lives in the output base, about
11 GB per checkout, and goes with it. If rustc fails with an internal
compiler error that names its incremental state, or a crate's own rlib fails to link with
`Undefined symbols ... .llvm.<hash>`, run `make clean-incremental`. A release (`--config=release`)
and CI compile from scratch.
