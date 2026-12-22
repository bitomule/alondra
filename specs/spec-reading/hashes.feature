@spec:spec-reading.hashes
@decision:spec-engine/engine-reads-through-its-caller
Feature: The service hashes the files the spec engine only fingerprints
  Recording a validation has the spec engine read a task's commit and its
  base, and the engine fingerprints every file a component owns or names:
  most of them, captures above all, are only hashed. For those the service
  hands the engine the file's SHA-256 instead of its bytes, keeps that hash
  by the git object the file is, and keeps none of the bytes. A git object
  is named by its content, so its hash never changes.

  @id:hash-is-the-files-sha256 @unit
  Scenario: The hash of a file is the SHA-256 of its bytes
    Given a commit that holds "capture.png"
    When the service is asked for the hash of "capture.png" and of a path the commit does not hold
    Then it answers the SHA-256 of the bytes the commit holds, in lowercase hexadecimal, and nothing for the other path

  @id:hashed-bytes-are-not-kept @unit
  Scenario: Hashing a file keeps none of its bytes
    Given a commit that holds "capture.png", which no read has taken yet
    When the service hashes "capture.png"
    Then neither the commit nor the service keeps its bytes

  @id:an-object-is-hashed-once @unit
  Scenario: The same file in the base is not asked of git again
    Given "capture.png", which the service already hashed for a task's commit
    When "capture.png" is hashed for the commit's base, which holds the same file
    Then git is not started and the hash is the same
    And reading "capture.png" still answers its bytes

  @id:hashes-change-no-fingerprint @unit
  Scenario: Hashing changes no fingerprint
    Given a commit of a project with specs whose component owns a source file, an empty file and a binary file
    When the spec engine reads the commit through the service, and again through the bytes of its files alone
    Then every fingerprint is the same

  @id:proposal-over-a-commit @unit
  Scenario: A proposal over a commit hashes what it leaves alone through the commit
    Given a commit that holds "capture.png" and "moves.rs", and a proposal that changes "moves.rs" and removes "gone.rs"
    When the service hashes the three files as the proposal leaves them
    Then "capture.png" is hashed by the commit, which keeps none of its bytes
    And "moves.rs" is the SHA-256 of the proposed text, and "gone.rs" has no hash
