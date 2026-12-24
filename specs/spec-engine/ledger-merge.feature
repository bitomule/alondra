@spec:spec-engine.ledger-merge
@decision:ledger-entries-keep-recent-fingerprints
Feature: Two versions of a ledger entry join into one
  Two branches that each recorded the same entry have two versions of it. The engine joins them
  into one that keeps the fingerprints of both, so neither branch loses what it validated and git
  never has to stop on the ledger. Joining takes the newest fingerprint of each side in turn, ours
  first, and keeps the 8 first. It reads only the two versions: the version both started from is
  not needed. Joining makes no claim about the merged tree: an entry whose current fingerprint
  neither side validated is still stale after the join.

  @id:suites-keep-both-sides @unit
  Scenario: Two suite entries keep the fingerprints of both sides
    Given our entry of "billing/unit" holds inputs = ["sha256:<B>", "sha256:<A>"]
    And their entry holds inputs = ["sha256:<C>", "sha256:<A>"]
    When the two are joined
    Then the bytes are inputs = ["sha256:<B>", "sha256:<C>", "sha256:<A>"] and a line break

  @id:newest-of-each-side-survives @unit
  Scenario: With more than 8 fingerprints the newest of each side are kept
    Given our entry holds 8 fingerprints "sha256:<O1>" to "sha256:<O8>", newest first
    And their entry holds 8 other fingerprints "sha256:<T1>" to "sha256:<T8>", newest first
    When the two are joined
    Then the entry holds "sha256:<O1>", "sha256:<T1>", "sha256:<O2>", "sha256:<T2>", "sha256:<O3>", "sha256:<T3>", "sha256:<O4>", "sha256:<T4>", in that order

  @id:scenario-records-keep-both-sides @unit
  Scenario: Two scenario entries keep the records of both sides, kind by kind
    Given our entry of "billing.refunds/full" holds an "[ [adequate] ]" record at "sha256:<A>" met
    And their entry holds an "[ [adequate] ]" record at "sha256:<B>" met and a "[ [judged] ]" record at "sha256:<J>" met with one evidence fingerprint
    When the two are joined
    Then the entry holds the "[ [adequate] ]" records "sha256:<A>" then "sha256:<B>", and the "[ [judged] ]" record "sha256:<J>" with its evidence

  @id:unmet-wins-at-the-same-fingerprint @unit
  Scenario Outline: Both sides judged the same fingerprint
    Given our entry of "billing.refunds/full" holds an "[ [adequate] ]" record at "sha256:{A}" with verdict "<ours>"
    And their entry holds an "[ [adequate] ]" record at "sha256:{A}" with verdict "<theirs>"
    When the two are joined
    Then the entry holds one record at "sha256:{A}" with verdict "<joined>"

    Examples:
      | ours  | theirs | joined |
      | met   | met    | met    |
      | met   | unmet  | unmet  |
      | unmet | met    | unmet  |

  @id:format-1-sides-join @unit
  Scenario: A side written by an earlier build joins like any other
    Given our entry is the format 1 fixture of a suite holding inputs = "sha256:<A>"
    And their entry holds inputs = ["sha256:<B>"]
    When the two are joined
    Then the bytes are inputs = ["sha256:<A>", "sha256:<B>"] and a line break

  @id:joining-is-stable @unit
  Scenario: Joining an entry with itself changes nothing
    Given an entry written by this build holding 3 suite fingerprints
    When it is joined with an identical copy of itself
    Then the bytes are the same as the entry's

  @id:unreadable-side-is-not-joined @unit
  Scenario: A side the engine cannot read is not joined
    Given our entry holds inputs = ["sha256:<A>"]
    And their entry is not valid TOML
    When the two are joined
    Then the engine answers "invalid_ledger" naming their side and hands back no bytes

  @id:joined-entry-is-still-checked @unit
  Scenario: Joining does not make the merged tree valid
    Given the current fingerprint of "billing/unit" in the merged tree is "sha256:<M>"
    And our entry holds ["sha256:<B>"] and theirs holds ["sha256:<C>"]
    When the two are joined and the merged tree is reported
    Then the suite is "stale"
