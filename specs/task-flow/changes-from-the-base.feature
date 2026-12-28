@spec:approved-specs.changes-from-the-base
Feature: Files that came only from the base do not count as changed after validation
  A validator delivers only the code its round received. Once a branch is brought up to date
  with its base, the files it gets from the base differ from the commit the implementer handed
  over without being the task's work: a file counts as coming from the base when the handed-over
  commit had it as at the fork and the new commit has it as on the base. Those files do not count
  as changed after validation. Everything else still does, a file set back to the base's text by
  the task included, and what the base changed in a scenario's inputs is still caught by the
  ledger's fingerprints.

  Background:
    Given a task in stages whose round 1 validated commit "c1", which forked from "main" at "b1" and changed "crates/billing/src/lib.rs"
    And "main" moved to "b2", which changed only "crates/catalog/src/lib.rs"

  @id:base-files-do-not-count @unit
  Scenario: A file brought in from the base does not count
    Given commit "c2" brings "b2" into "c1" and changes nothing else
    When Alondra reads "c2" against "main" at "b2"
    Then no file counts as changed after validation

  @id:own-changes-still-count @unit
  Scenario: A base file the task then changes still counts
    Given commit "c2" brings "b2" into "c1" and changes "crates/catalog/src/lib.rs" to a text "b2" does not have
    When Alondra reads "c2" against "main" at "b2"
    Then the files changed after validation are exactly "crates/catalog/src/lib.rs"

  @id:reverting-to-the-base-still-counts @unit
  Scenario: A task file set back to the base's text still counts
    Given commit "c2" brings "b2" into "c1" and sets "crates/billing/src/lib.rs" back to its text on "main"
    When Alondra reads "c2" against "main" at "b2"
    Then the files changed after validation are exactly "crates/billing/src/lib.rs"
