# bazel/env: developer tools pinned by Bazel

`simpool` is pinned in `bazel/env/pins.json` (URL and sha256 of its release), which
`bazel/env/tools.bzl` reads to fetch it. Each pinned version is prepared once for the whole Mac, in
`~/Library/Caches/alondra/tools/<tool>/<sha256>/<tool>`, and every checkout and worktree that pins
the same version runs that copy. Nothing has to be installed by hand:

- **Launchers.** bazelisk runs `tools/bazel` before every Bazel command (`.bazeliskrc`). It installs
  `bazel/env/launcher.py` into `~/.local/bin` as `simpool`, and never replaces a file it
  did not put there: it leaves it and `bazel/env/foreign_tools.py` says so on stderr before the
  command, naming the file, its kind and the command that replaces it keeping a
  backup (`mv <file> <file>.bak && install -m 755 bazel/env/launcher.py <file>`). A copy of the tool
  ahead of the launcher on `PATH` is reported the same way. Until you replace it, that copy is what
  runs, whatever the repo pins. Keep `~/.local/bin` on `PATH`, ahead of any Homebrew copy.
  Apple silicon only; the wrapper does nothing on CI.
- **Launching never builds.** Inside a repository that pins the tool, the launcher runs the copy
  prepared for the pinned version at once, without Bazel and without the build queue. When that
  version is not prepared it ends with one line that says to run `make tools`; it never runs a copy
  found on `PATH` there. Outside such a repository it runs the next copy of the tool on `PATH`.
- **Preparing.** `make tools` (`bazel/env/ensure.sh`) prepares every version the checkout pins that
  the cache lacks, with one `bazel run //bazel/env:store_pinned_tools`, and keeps a built file only
  when its sha256 is the pinned one. `tools/bazel` runs it before each Bazel command too, so updating
  `main` and building prepares a new version once. With every version in the cache it runs no Bazel.
- **Bumping a tool.** Change its `url` and `sha256` in `pins.json` in one PR. For simpool, bump the
  test runner archive in `tools.bzl` with it: they come from the same release.
- **Snapshot tests.** The iOS snapshot targets pass the pinned simpool's path to the test runner as
  `SIMPOOL_BIN` (`SIMPOOL_TEST_ENV` from `@simpool_env//:env.bzl`), because a test action has no PATH.
  They need no prepared `simpool`.

Nothing is downloaded until something builds it: the Rust and web builds never fetch any of it.
