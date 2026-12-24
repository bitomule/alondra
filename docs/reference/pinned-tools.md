# Pinned developer tools

How the developer tools this repository pins are prepared once for the whole Mac. The specs under
`specs/pinned-tools/` are the source of truth; where this page disagrees with one, the spec wins.

## Pinned developer tools
<!-- section: pinned-tools.pinned-tools-overview explains: pinned-tools.pinned-tools, decision:pinned-tools-live-in-one-mac-cache -->

The repository pins the developer tools it needs (today `simpool`) by URL and SHA-256 in
`bazel/env/pins.json`. Each pinned version is prepared once for the whole Mac, in
`~/Library/Caches/alondra/tools/<tool>/<sha256>/<tool>`, and every checkout and worktree that pins
the same version uses that copy. Preparing is an explicit step, `make tools`
(`bazel/env/ensure.sh`), which the Bazel wrapper also runs before each Bazel command of the
checkout: it runs Bazel only for a version the cache does not hold, and keeps the built file only
when its SHA-256 is the pinned one. The launcher Bazel installs into `~/.local/bin` never builds:
inside a repository that pins the tool it runs the prepared copy at once, or ends with one line
that says to run `make tools`, and it never falls back to a copy on PATH there. Outside such a
repository it runs the next copy on PATH.

