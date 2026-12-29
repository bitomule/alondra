@spec:spec-engine-ledger.ledger-format
@decision:spec-cli/project-format-sets-the-ledger-format
Feature: The ledger is written in the format the project reads
  The "format" of "alondra.toml" says which ledger the branch's own engine reads. Format 1 holds one
  fingerprint per entry, a string for a suite and one table per kind for a scenario or a section.
  Format 2 keeps the last 8 fingerprints, as "spec-engine.ledger" says. The engine reads both
  whatever the project declares, and writes the one its project declares, so a newer alondra
  recording on a branch made before format 2 writes what that branch's own tests can read. A
  project moves to format 2 by changing "format = 2" in a commit of its own.
  Recording never destroys what it was not asked to record: in an entry of a scenario, the kind
  that is not being recorded keeps every record it holds, as a list when it holds several, since
  format 1 has no way to write them. Releases 0.3.83 to 0.3.85 wrote such lists in every project.
  Releases from 0.3.86 wrote them back as repeated tables, which is not TOML: the engine does not
  read such a file, and its message says how to repair it.

  @id:format-1-suite @unit
  Scenario: A suite recorded in a project of format 1
    Given a project whose "alondra.toml" has "format = 1" and a component "billing" with a suite "unit"
    When the suite is recorded as passed at "sha256:<B>"
    Then the engine hands back the path "specs/ledger/billing/suites/unit.toml" and the bytes inputs = "sha256:<B>" and a line break

  @id:format-1-scenario @unit
  Scenario: A scenario recorded in a project of format 1
    Given a project whose "alondra.toml" has "format = 1" and the scenario "billing.refunds/full"
    When its adequacy is recorded as "met"
    Then its bytes are exactly 3 lines, each ending in a line break
    And line 1 is `[adequate]`
    And line 2 is `inputs = "<the adequacy fingerprint>"`
    And line 3 is `verdict = "met"`

  @id:format-1-rewrites-a-longer-entry @unit
  Scenario: Recording in a project of format 1 onto an entry of format 2
    Given a project whose "alondra.toml" has "format = 1" and the entry of "billing/unit" holds inputs = ["sha256:<B>", "sha256:<A>"]
    When the suite is recorded as passed at "sha256:<C>"
    Then its bytes are inputs = "sha256:<C>" and a line break

  @id:recording-keeps-the-other-kind @unit
  Scenario Outline: Recording one kind keeps every record of the other kind
    Given a project whose "alondra.toml" has "format = <format>"
    And the entry of the judged scenario "billing.refunds/audited" holds three "<other>" records written as a list, each header in double square brackets
    When its <recorded> is recorded as "met"
    Then the entry holds the three records of <other> unchanged and in the same order, as three tables with their headers in double square brackets
    And the project loads with that entry

    Examples:
      | format | recorded | other    |
      | 1      | adequacy | judged   |
      | 1      | judgment | adequate |
      | 2      | adequacy | judged   |
      | 2      | judgment | adequate |

  @id:format-1-single-record-is-one-table @unit
  Scenario: A list of one record that is not being recorded goes back to a table
    Given a project whose "alondra.toml" has "format = 1"
    And the entry of the judged scenario "billing.refunds/audited" holds one "judged" record written as a list, its header in double square brackets
    When its adequacy is recorded as "met"
    Then the entry holds one "[adequate]" table and then that record as one "[judged]" table

  @id:format-2-project-writes-lists @unit
  Scenario: A suite recorded in a project of format 2
    Given a project whose "alondra.toml" has "format = 2" and a component "billing" with a suite "unit"
    When the suite is recorded as passed at "sha256:<B>"
    Then its bytes are inputs = ["sha256:<B>"] and a line break

  @id:repeated-table-says-how-to-repair @unit
  Scenario Outline: A ledger file that repeats a table says how to repair it
    Given a ledger file that writes the table "[<kind>]" twice, with two different records
    When the project is loaded
    Then loading fails with "invalid_ledger" naming that file and the line of the second "[<kind>]"
    And the message says that the table "[<kind>]" is repeated, to write each of those headers of the file in double square brackets, and that this keeps every record
    And with each of those headers written in double square brackets the project loads with both records

    Examples:
      | kind      |
      | adequate  |
      | judged    |
      | reference |

  @id:format-1-reader-reads-what-is-written @unit
  Scenario: The reader of format 1 reads every entry written in a project of format 1
    Given the reader of format 1 exactly as the engine had it before format 2 existed, kept as a fixture
    And a project whose "alondra.toml" has "format = 1"
    When a suite, an adequacy, a judgment with its evidence and a reference section are each recorded there
    Then that reader reads each entry with the fingerprint and verdict recorded
