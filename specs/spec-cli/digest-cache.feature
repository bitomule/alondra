@spec:spec-cli.digest-cache
@decision:file-digests-are-remembered-by-git-object
Feature: A file git holds unchanged is not read again
  Every spec command fingerprints the files of the repository with SHA-256. A file git sees
  unchanged since it stored it has the content of a git object, so the commands remember the SHA-256
  of each git object they hashed, in "<git common dir>/alondra/sha256-by-object", one line
  "<object id> <sha256>" per object, shared by every worktree of the clone. A later command takes
  the remembered SHA-256 of such a file without reading it. A file changed since git stored it,
  a file git does not track and a symbolic link are always read from the disk. Fingerprints keep
  their value, so the ledger already recorded stays valid. Recording a verdict reads files and
  runs git, and never runs Bazel.

  @id:unchanged-file-takes-the-remembered-digest @unit
  Scenario: A file git holds unchanged takes the remembered SHA-256 without being read
    Given a linked worktree of a clone, whose tracked file "big.bin" git sees unchanged
    And the clone's common git dir remembers the SHA-256 of other bytes for the git object of "big.bin"
    When "alondra spec record" records a judgment whose fingerprint covers "big.bin"
    Then the entry it writes carries the fingerprint of the remembered SHA-256
    And once the remembered digests are deleted, "alondra spec validate" lists that judgment as stale

  @id:changed-file-is-read @unit
  Scenario: A file changed since git stored it is read from the disk
    Given a tracked file "big.bin" changed on disk since git stored it, and a SHA-256 of other bytes remembered for its stored git object
    When "alondra spec record" records a judgment whose fingerprint covers "big.bin"
    Then once the remembered digests are deleted, "alondra spec validate" lists nothing to validate

  @id:hashed-objects-are-remembered @unit
  Scenario: A command remembers the SHA-256 of each unchanged file it hashed
    Given a clone with nothing remembered, whose tracked file "big.bin" git sees unchanged
    When "alondra spec validate" runs
    Then "<git common dir>/alondra/sha256-by-object" holds the line "<object id of big.bin> <SHA-256 of big.bin>"

  @id:record-runs-no-bazel @unit
  Scenario: Recording a verdict runs no Bazel
    Given a PATH that holds only the system folders, with no "bazel" and no "bazelisk"
    When "alondra spec record" records a judgment
    Then it ends with 0 and writes the ledger entry of that judgment
