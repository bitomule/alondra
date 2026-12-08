@spec:spec-engine.ledger-format
@decision:project-format-sets-the-ledger-format
Feature: The ledger is written in the format the project reads
  The "format" of "alondra.toml" says which ledger the branch's own engine reads. Format 1 holds one
  fingerprint per entry, a string for a suite and one table per kind for a scenario or a section.
  Format 2 keeps the last 8 fingerprints, as "spec-engine.ledger" says. The engine reads both
  whatever the project declares, and writes only the one its project declares, so a newer alondra
  recording on a branch made before format 2 writes what that branch's own tests can read. A
  project moves to format 2 by changing "format = 2" in a commit of its own.

  @id:format-1-suite
  Scenario: A suite recorded in a project of format 1
    Given a project whose "alondra.toml" has "format = 1" and a component "billing" with a suite "unit"
    When the suite is recorded as passed at "sha256:<B>"
    Then the engine hands back the path "specs/ledger/billing/suites/unit.toml" and the bytes inputs = "sha256:<B>" and a line break

  @id:format-1-scenario
  Scenario: A scenario recorded in a project of format 1
    Given a project whose "alondra.toml" has "format = 1" and the scenario "billing.refunds/full"
    When its adequacy is recorded as "met"
    Then its bytes are exactly
      """
      [adequate]
      inputs = "<the adequacy fingerprint>"
      verdict = "met"
      """

  @id:format-1-rewrites-a-longer-entry
  Scenario: Recording in a project of format 1 onto an entry of format 2
    Given a project whose "alondra.toml" has "format = 1" and the entry of "billing/unit" holds inputs = ["sha256:<B>", "sha256:<A>"]
    When the suite is recorded as passed at "sha256:<C>"
    Then its bytes are inputs = "sha256:<C>" and a line break

  @id:format-2-project-writes-lists
  Scenario: A suite recorded in a project of format 2
    Given a project whose "alondra.toml" has "format = 2" and a component "billing" with a suite "unit"
    When the suite is recorded as passed at "sha256:<B>"
    Then its bytes are inputs = ["sha256:<B>"] and a line break

  @id:format-1-reader-reads-what-is-written @boundary:data
  Scenario: The reader of format 1 reads every entry written in a project of format 1
    Given the reader of format 1 exactly as the engine had it before format 2 existed, kept as a fixture
    And a project whose "alondra.toml" has "format = 1"
    When a suite, an adequacy, a judgment with its evidence and a reference section are each recorded there
    Then that reader reads each entry with the fingerprint and verdict recorded
