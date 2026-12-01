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

At most 100,000 hashes are kept; past that the kept ones are dropped and asked of git again when
needed. A proposal over a commit hashes the files it changes from their proposed text and the
rest through the commit, the same way.
