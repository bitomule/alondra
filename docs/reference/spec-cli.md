# The spec commands

The `alondra spec` commands and `alondra-spec`, the same commands alone. The specs under
`specs/spec-cli/` are the source of truth.

## One crate for both commands
<!-- section: spec-cli.same-commands-overview explains: spec-cli.same-commands, spec-cli.boundary, decision:ci-builds-the-spec-validator-from-the-pull-request -->

The spec commands live in a crate of their own that uses no crate of the workspace other than the
spec engine. `alondra spec` and the binary `alondra-spec` both run it, so for the same repository
they print the same report and end with the same exit code: 0 when everything is valid, 1 when
something is left to validate, 2 when the specs cannot be read. A continuous integration run builds
`alondra-spec` with Bazel in a few minutes, without the rest of Alondra.

## Remembered file digests
<!-- section: spec-cli.digest-cache-overview explains: spec-cli.digest-cache, decision:file-digests-are-remembered-by-git-object -->

The spec commands fingerprint every file of the repository with SHA-256. Most files are exactly a
git object, so the commands remember the SHA-256 of each object they hashed in
`<git common dir>/alondra/sha256-by-object`, which every worktree of the clone shares. A file git
sees unchanged is then not read again; a changed, untracked or symbolically linked file always
is. A digest is remembered only when the file did not change while it was compared and read. The
fingerprints keep their value, so recorded ledger entries stay valid. None of the commands that
record or validate runs Bazel.

## Lint, and citing code
<!-- section: spec-cli.lint-overview explains: spec-cli.lint, spec-engine.lint -->

`alondra spec lint` warns where a validation rests on more than it is about. One finding is not a
warning: `line_reference`, a spec or a document a validation reads that cites a file and a line
number. It ends the command with 1 and fails the repository's own check. A line number is wrong as
soon as the code above it changes, so documents cite the file and the symbol (a function, a type or a
constant), which stays true when the code moves. For the same reason a document is not judged against
the code: what it says is compared by a test, or generated.
