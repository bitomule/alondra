@spec:spec-cli.declared-format
@decision:project-format-sets-the-ledger-format @bazel
Feature: The spec commands write the ledger the checkout reads
  The commands "alondra spec run" and "alondra spec merge-ledger" and the tool record_validation write
  each entry in the ledger format of the checkout they run in, so installing a newer alondra never
  breaks a branch made before a change of format. The one exception is a join of two versions
  that hold different fingerprints: "merge-ledger" keeps both, as a list, in either format.

  @id:run-on-a-checkout-of-format-1
  Scenario: A suite run on a branch made before format 2
    Given a git checkout whose "alondra.toml" has "format = 1" and a component "billing" whose suite "unit" passes
    When "alondra spec run billing --suite unit" of this build runs there
    Then it ends with 0 and "specs/ledger/billing/suites/unit.toml" holds inputs = "<the fingerprint of the suite>" and a line break
    And the reader of format 1 kept as a fixture reads the whole ledger of that checkout

  @id:record-on-a-checkout-of-format-1
  Scenario: A judgment recorded on a branch made before format 2
    Given a git checkout whose "alondra.toml" has "format = 1" and the scenario "billing.refunds/full"
    When record_validation of this build writes "billing.refunds/full" as "adequate" with the verdict "met" there
    Then the entry holds one "[adequate]" table with the current fingerprint and verdict "met"

  @id:merge-driver-on-a-checkout-of-format-1
  Scenario: The merge driver in a checkout of format 1
    Given a git checkout whose "alondra.toml" has "format = 1", ours holding inputs = "sha256:<B>" and theirs holding inputs = "sha256:<C>"
    When "alondra spec merge-ledger <common> <ours> <theirs> specs/ledger/billing/suites/unit.toml" runs there
    Then it ends with 0 and our file holds inputs = ["sha256:<B>", "sha256:<C>"] and a line break

  Scenario Outline: A checkout of format 2 gets its entries as lists
    Given a git checkout whose "alondra.toml" has "format = 2", with a component "billing" whose suite "unit" passes and the scenario "billing.refunds/full"
    When <writer> there
    Then <entry> holds <content>

    Examples:
      | writer                                                                                                                                             | entry                                                             | content                                                                                                                    |
      | "alondra spec run billing --suite unit" runs                                                                                                       | "specs/ledger/billing/suites/unit.toml"                           | inputs = ["{the fingerprint of the suite}"] and a line break                                                               |
      | record_validation writes "billing.refunds/full" as "adequate" with the verdict "met"                                                               | "specs/ledger/billing/scenarios/billing.refunds/full.toml"        | one "adequate" table, its header in double square brackets, with the current fingerprint and verdict "met"                 |
      | "alondra spec merge-ledger", with ours and theirs both holding inputs = "sha256:{B}", runs                                                          | our file                                                          | inputs = ["sha256:{B}"] and a line break                                                                                    |
