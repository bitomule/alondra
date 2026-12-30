# Reading specs in the service

How the service reads a task's commits for the spec engine.

## Hashing without keeping the bytes
<!-- section: spec-reading.hashes-overview explains: spec-reading.hashes, spec-reading.boundary, boundary:spec-reading -->

Recording a validation has the spec engine read a task's commit and its base, straight from git's
objects. The engine parses the specs, the boundaries and the test files, and only hashes the rest
of the files it fingerprints: in a repository whose owned files reach about a gigabyte, mostly
captures, that rest is almost everything. For those files the service answers the SHA-256 of the
bytes git holds and keeps that hash by the git object, whose name is already the hash of its
content, so the hash never goes stale and the same file in the base or in the next validation is
never asked of git again. It keeps none of those bytes. The fingerprints stay exactly what they
were when the engine hashed every file itself, so nothing validated before goes stale.

The kept hashes take at most 4 MB; past that they are dropped and asked of git again when
needed. A proposal over a commit hashes the files it changes from their proposed text and the
rest through the commit, the same way.

## What reading a commit takes
<!-- section: spec-reading.reading-memory-overview explains: spec-reading.reading-memory -->

The engine reads a file of the ledger only when the answer asks for it, and its checks share the
list of their inputs, so reading a project of 3,000 rules with a ledger of 40 MB allocates at most
80 MB at once. Readings are not limited in number or moved to another process: each one is made
small instead.

## What is kept of the commits read
<!-- section: spec-reading.kept-answers-overview explains: spec-reading.kept-answers -->

The service keeps what it read so the same commit is not read again, within 64 MB counted in
bytes: 40 MB of readings, 8 MB of file contents, 6 MB of file lists and 4 MB of hashes. A kept
reading is shared with whoever asks for it, not copied. A reading made after a result was recorded
replaces the one of the same commit with the earlier ledger, which nobody can ask for again.
