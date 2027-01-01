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
sees unchanged is then not read again; a changed file always
is read. A digest is remembered only when the file did not change while it was compared and read. The
fingerprints keep their value, so recorded ledger entries stay valid. None of the commands that
record or validate runs Bazel.

## Lint, and citing code
<!-- section: spec-cli.lint-overview explains: spec-cli.lint, spec-engine-lint.lint -->

`alondra spec lint` warns where a validation rests on more than it is about. One finding is not a
warning: `line_reference`, a spec or a document a validation reads that cites a file and a line
number. It ends the command with 1 and fails the repository's own check. A line number is wrong as
soon as the code above it changes, so documents cite the file and the symbol (a function, a type or a
constant), which stays true when the code moves. For the same reason a document is not judged against
the code: what it says is compared by a test, or generated.

## Probata projects
<!-- section: spec-cli.probata-overview explains: spec-cli.probata-projects, decision:probata-is-the-spec-engine -->

A project can have its specs read by Probata: its `alondra.toml` says `engine = 'probata'` in
`[specs]`. The specs are Gherkin `.feature` files, and `probata.toml` holds the settings of the
extension that runs their tests. The spec commands then read and run, and `record_validation` records, through the Probata
library Alondra is built with, and still end with 0, 1 or 2. `validate --json` adds the engine and
its version to the report. The ledger is the git ref `refs/probata/ledger`: it never shows in a
branch or a pull request, and `run` and `record_validation` fetch it and push it to the remote by themselves,
so `run --commit` has nothing to commit. `validate` also fetches the remote's copy of it before it
lists, so a clone that never fetched the ledger does not list as missing what the remote holds; a
remote that cannot be read costs one line on the error output and never the command, and
`PROBATA_OFFLINE=1` makes no call. A continuous integration run that can only read sets
`PROBATA_NO_SHARE=1`, and nothing is pushed.

The check of a pull request runs on Linux, where the Apple tests cannot run: each declares
`target_compatible_with = APPLE_ONLY` (`apple/swift.bzl`), so Bazel skips it and says so. The check
runs `bazelisk test --config=ci --build_tests_only //...`, every test Linux can run, and then
`validate`, which passes only when the ledger holds a green run of every test at the content of that
tree. That run is made on a Mac, with `alondra-spec run`, and shared through `refs/probata/ledger`:
Linux never stands for the Apple tests.

Alondra links Probata 0.14. A rule with a test is valid when a file cites it and one run of every test
of the project, cited by a rule or not, passed together at the content of the commit: `validate`
lists that run as `run complete` until the ledger holds a green line for that content, and a test that
failed in it as `test`. Changing the code, a test or a rule expires no result by itself; the next run
covers it, and with the Bazel extension (2.0.0) Bazel repeats only the targets whose inputs changed. The
ledger keeps one line per run, so a squash, a revert or another branch at the same content finds it and
runs nothing. `run` without a component makes that run; `run <component>` runs only the tests of that
component and records nothing. A runner that declares `inputs` in `probata.toml` is a run apart, named
after the runner. No group of rules is reviewed: a parent rule is proved by its own checks and its
children, and a composition recorded by an earlier version counts for nothing. Whether a test proves its rule is answered with its
verdict and never recorded, and no report waits for it. No command records a judgment: an agent uses
`record_validation` and a person `probata judge`. `lint`, `replay`, `packet`,
`merge-ledger` and `register-merge-driver` belong to Alondra's own engine and say so on a Probata
project. Without the key nothing changes.
