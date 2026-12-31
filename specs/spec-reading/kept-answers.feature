@spec:spec-reading.kept-answers
@decision:readings-of-specs-are-made-smaller @bazel
Feature: What the service keeps of the specs it read has a ceiling
  The service keeps the commits it read, so the same commit is not read again. What it keeps is
  bounded by its size, and a reading nobody can ask for again is let go, so it does not grow with
  the hours the service has been running.

  Scenario: What is kept of the commits read fits in 64 MB
    Given 20 worktrees of a project with 3,000 rules, each at a commit of its own
    When the service reads the 20 commits one after another
    Then what it keeps of them is at most 64 MB (67,108,864 bytes)
    And reading the last 8 of them again makes no new reading

  Scenario: A result recorded since replaces the reading that was kept
    Given a commit of a project with 3,000 rules the service has read once
    When 10 times a result is recorded in the ledger and the service reads that commit again
    Then what it keeps at the end is at most 1 MB (1,048,576 bytes) above what it kept after the first reading
