@spec:spec-engine-ledger.ledger
@decision:ledger-holds-fingerprints-only
@decision:spec-engine/ledger-entries-keep-recent-fingerprints
Feature: The ledger records what was validated, and nothing else
  The ledger is the folder "ledger" inside the specs folder. It keeps one
  small TOML file per suite, per scenario and per reference section, so two branches only collide when they validate the same thing.
  A file holds fingerprints and verdicts: no dates, no names, no free text.
  Each entry keeps the last 8 fingerprints it was validated at, newest first, so a branch that
  validated an older state and a branch that validated a newer one both stay certified after
  their entries are joined.
  The engine never writes files; it hands the caller the path and the bytes.
  This is format 2 of the ledger, the one a project whose "alondra.toml" has "format = 2" writes;
  a project of "format = 1" writes format 1, as "spec-engine.ledger-format" says.

  @id:suite-entry @unit
  Scenario: The entry of a suite that passed
    Given a component "billing" with a suite "unit" in a project whose specs folder is "specs"
    When the suite is recorded as passed
    Then the engine hands back the path "specs/ledger/billing/suites/unit.toml"
    And its bytes are one line, inputs = ["<the fingerprint of the suite>"], ending in a line break

  @id:suite-entry-keeps-earlier-fingerprints @unit
  Scenario: A suite recorded again at a new fingerprint keeps the earlier ones after it
    Given the entry of the suite "billing/unit" holds inputs = ["sha256:<B>", "sha256:<A>"]
    When the suite is recorded as passed at the fingerprint "sha256:<C>"
    Then its bytes are inputs = ["sha256:<C>", "sha256:<B>", "sha256:<A>"] and a line break

  @id:same-fingerprint-moves-first @unit
  Scenario: Recording a fingerprint the entry already holds moves it first without repeating it
    Given the entry of the suite "billing/unit" holds inputs = ["sha256:<B>", "sha256:<A>"]
    When the suite is recorded as passed at the fingerprint "sha256:<A>"
    Then its bytes are inputs = ["sha256:<A>", "sha256:<B>"] and a line break

  @id:ninth-fingerprint-drops-the-oldest @unit
  Scenario: An entry keeps the 8 newest fingerprints
    Given the entry of the suite "billing/unit" holds 8 fingerprints, the oldest being "sha256:<A>"
    When the suite is recorded as passed at a ninth fingerprint "sha256:<I>"
    Then the entry holds 8 fingerprints, "sha256:<I>" first, and "sha256:<A>" is no longer in it

  @id:scenario-entry @unit
  Scenario: The entry of a scenario
    Given the scenario "billing.refunds/full" of the component "billing"
    When its adequacy is recorded as "met"
    Then the engine hands back the path "specs/ledger/billing/scenarios/billing.refunds/full.toml"
    And its bytes are exactly 3 lines, each ending in a line break
    And line 1 is the header "adequate" in double square brackets, with no space
    And line 2 is `inputs = "<the adequacy fingerprint>"`
    And line 3 is `verdict = "met"`

  @id:verdict-belongs-to-its-fingerprint @unit
  Scenario: A new verdict at a new fingerprint goes first and keeps the earlier verdicts
    Given the entry of "billing.refunds/full" holds one "[ [adequate] ]" record at "sha256:<A>" with verdict "met"
    When its adequacy is recorded as "unmet" at "sha256:<B>"
    Then the entry holds two "[ [adequate] ]" records: first "sha256:<B>" with verdict "unmet", then "sha256:<A>" with verdict "met"

  @id:second-verdict-keeps-the-first @unit
  Scenario: Recording the judgment of a scenario that already has its adequacy
    Given a scenario tagged "@judged:capture" whose entry already holds "[ [adequate] ]" records
    When its judgment is recorded as "met" with the evidence bytes of "refund.png"
    Then the new bytes keep every "[ [adequate] ]" record unchanged and add a "[ [judged] ]" record with inputs, verdict and an "evidence" list holding the fingerprint of those bytes

  @id:valid-when-current-fingerprint-is-held @unit
  Scenario Outline: An entry is valid when it holds the current fingerprint
    Given the current fingerprint of the suite "billing/unit" is "sha256:{B}"
    And its entry holds inputs = <held>
    When the project is reported
    Then the suite is "<state>"

    Examples:
      | held                                     | state |
      | ["sha256:<B>"]                           | valid |
      | ["sha256:<C>", "sha256:<B>", "sha256:<A>"] | valid |
      | ["sha256:<C>", "sha256:<A>"]               | stale |

  @id:verdict-at-the-current-fingerprint-decides @unit
  Scenario Outline: The verdict that counts is the one recorded at the current fingerprint
    Given the current adequacy fingerprint of "billing.refunds/full" is "sha256:{B}"
    And its entry holds the records <records>
    When the project is reported
    Then its adequacy is "<state>"

    Examples:
      | records                                          | state |
      | "sha256:<C>" unmet, then "sha256:<B>" met        | valid |
      | "sha256:<C>" met, then "sha256:<B>" unmet        | unmet |
      | "sha256:<C>" met, then "sha256:<A>" met          | stale |

  @id:judgment-needs-its-evidence @unit
  Scenario Outline: A judgment that needs evidence cannot be recorded without it
    Given a scenario tagged "<tag>"
    When its judgment is recorded with <evidence>
    Then the engine answers "<answer>"

    Examples:
      | tag             | evidence                    | answer            |
      | @judged:capture | no evidence                 | evidence_required |
      | @judged:capture | a file named "refund.mov"   | evidence_required |
      | @judged:capture | a file named "refund.png"   | recorded          |
      | @judged:video   | a file named "refund.png"   | evidence_required |
      | @judged:video   | a file named "refund.mp4"   | recorded          |
      | @judged         | no evidence                 | recorded          |

  @id:evidence-kinds-by-extension @unit
  Scenario Outline: Which files are captures and which are videos
    Given an evidence file named "<name>"
    When its kind is asked for
    Then it is "<kind>"

    Examples:
      | name        | kind    |
      | a.png       | capture |
      | a.jpg       | capture |
      | a.jpeg      | capture |
      | a.webp      | capture |
      | a.mov       | video   |
      | a.mp4       | video   |
      | a.webm      | video   |
      | a.txt       | none    |
      | a.PNG       | none    |

  @id:unmet-verdict-is-recorded @unit
  Scenario: A verdict that the scenario is not met
    Given the scenario "billing.refunds/full"
    When its adequacy is recorded as "unmet"
    Then the entry holds a record with verdict = "unmet" and the report shows the scenario as "unmet"

  @id:reference-entry @unit
  Scenario: The entry of a reference section
    Given a reference section "billing.overview"
    When it is recorded as "met"
    Then the engine hands back the path "specs/ledger/reference/billing.overview.toml" holding one "[ [reference] ]" record with its fingerprint and verdict

  @id:reads-entries-written-by-format-1 @unit
  Scenario: Entries written by an earlier build still read
    Given the ledger files kept as fixtures of format 1, each holding one fingerprint as a string and one table per kind
    When a project that contains them is loaded
    Then every entry is read as holding that one fingerprint with the verdict written in it

  @id:format-1-entry-recorded-again @unit
  Scenario: Recording onto an entry written by an earlier build writes the current format
    Given a project whose "alondra.toml" has "format = 2" and the format 1 fixture of a suite entry holding inputs = "sha256:<A>"
    When the suite is recorded as passed at "sha256:<B>"
    Then its bytes are inputs = ["sha256:<B>", "sha256:<A>"] and a line break

  @id:reads-entries-written-by-format-2 @unit
  Scenario: Entries written by this build read back the same
    Given the ledger files kept as fixtures of format 2, holding several fingerprints per entry
    When a project that contains them is loaded
    Then every record is read with its fingerprint and verdict, in the order written

  @id:unreadable-entry-is-a-problem @unit
  Scenario Outline: A ledger file the engine cannot trust
    Given a ledger file that <defect>
    When the project is loaded
    Then loading fails with "invalid_ledger" naming that file

    Examples:
      | defect                                         |
      | is not valid TOML                              |
      | has a key "note"                               |
      | has a verdict "maybe"                          |
      | has inputs that are not a fingerprint          |
      | holds 9 fingerprints for one kind              |
      | holds the same fingerprint twice for one kind  |

  @id:judged-entry-needs-its-evidence @unit
  Scenario Outline: A judged entry written by hand without evidence
    Given a scenario tagged "<tag>" and a ledger file whose "[ [judged] ]" record holds its current fingerprint, verdict "met" and no "evidence"
    When the project is loaded
    Then <outcome>

    Examples:
      | tag             | outcome                                                        |
      | @judged:capture | loading fails with "evidence_required" naming that ledger file |
      | @judged:video   | loading fails with "evidence_required" naming that ledger file |
      | @judged         | the project loads and the judgment is "valid"                  |

  @id:oversized-entry-is-a-problem @unit
  Scenario: A ledger file beyond the size limit
    Given a ledger file of 65536 bytes, and another of 65537 bytes
    When a project that contains each is loaded
    Then the first loads and the second fails with "too_large" naming that ledger file

  @id:entry-of-nothing-is-ignored @unit
  Scenario: An entry left behind by a scenario that no longer exists
    Given a ledger file for the scenario "billing.refunds/gone" and no such scenario
    When the project is loaded and reported
    Then the project loads and the report lists that path under "leftover"

  @id:recording-unknown-subject-is-a-problem @unit
  Scenario: Recording a verdict for something that does not exist
    Given a project with no scenario "billing.refunds/gone"
    When its adequacy is recorded
    Then the engine answers "unknown_subject" and hands back nothing

  @id:judgment-of-plain-scenario-is-a-problem @unit
  Scenario: Recording a judgment for a scenario that is not judged
    Given a scenario with no "@judged" tag
    When its judgment is recorded
    Then the engine answers "not_judged" and hands back nothing
