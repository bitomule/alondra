+++
id = "pinned-tools-live-in-one-mac-cache"
title = "Pinned developer tools are prepared once per version for the whole Mac, and launching one never builds"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

The launcher of a pinned tool ran Bazel to build the tool inside each checkout when the checkout had not built it yet. A plain `simpool status` in a checkout that had never built it waited 18 minutes in the shared Bazel build queue and started a Bazel server of about 1.4 GB for that checkout. Every new worktree paid the same cost for the same version.

## Decision

A pinned tool is prepared once per pinned version, keyed by the SHA-256 the repository pins (`bazel/env/pins.json`), in `~/Library/Caches/alondra/tools/<tool>/<sha256>/<tool>`, shared by every checkout and worktree of the Mac. Preparing is an explicit step: `make tools` (`bazel/env/ensure.sh`), which the repository's Bazel wrapper also runs before a Bazel command. It builds the tool with Bazel only when the cache lacks that version, and keeps it only when its SHA-256 matches the pin. The launcher only reads the cache: it runs the prepared copy, or ends at once with one line that says how to prepare it. Inside a repository that pins the tool it never runs a copy found on PATH; outside one it runs the next copy on PATH.

## Consequences

Starting a pinned tool takes the time of the tool itself. A checkout whose pinned version nobody prepared yet gets an error until `make tools` or a Bazel command runs there. The cache keeps one copy per version ever prepared; deleting it only means preparing again. `bazel_env` is no longer needed.

## Confirmation

`legacy.pinned-tools`.
