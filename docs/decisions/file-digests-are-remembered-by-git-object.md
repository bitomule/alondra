+++
id = "file-digests-are-remembered-by-git-object"
title = "The spec commands remember the SHA-256 of each git object they hashed"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

Every `alondra spec` command read and hashed every file of the repository: 7,629 files and 980 MB, 868 MB of them snapshot images, on each `record`, `validate` and `run`. That took 4 seconds on an idle Mac and up to 90 seconds on a loaded one, and a loop of 20 to 30 recorded verdicts took one to two minutes. Fingerprints are SHA-256 over the bytes (`engine-reads-through-its-caller`), so they cannot switch to git's own object ids without making the whole ledger stale.

## Decision

The command remembers, in `<git common dir>/alondra/sha256-by-object`, the SHA-256 of the content of each git object it hashed, one line `<object id> <sha256>` per object. A regular file git sees unchanged takes the SHA-256 remembered for its object without being read. A file changed since git stored it, a file git does not track and a symbolic link are read from the disk. A digest is remembered only when the file's size, times and inode were the same before git compared it and after it was read, so a file changed meanwhile is never remembered under another content's object.

## Consequences

A command reads only the files changed since git stored them, in any worktree of the clone. Fingerprints keep their value. The file grows by about a hundred bytes per new object hashed; deleting it only means hashing again. A command that cannot run git hashes every file, as before.

## Confirmation

`spec-cli.digest-cache`.
