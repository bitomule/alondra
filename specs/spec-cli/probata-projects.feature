@spec:spec-cli.probata-projects
@decision:probata-is-the-spec-engine
Feature: The spec commands work on a Probata project
  A project whose "alondra.toml" sets "engine = 'probata'" in "[specs]" keeps its specs in the
  Probata language. "alondra spec" and "alondra-spec" read, run and record them through the Probata
  library Alondra is built with, and end with the exit codes of today: 0 when everything is valid,
  1 when something is left to validate, 2 when the specs cannot be read. A project without that key
  is read by Alondra's own engine, as before.

  Background:
    Given a git checkout whose "alondra.toml" has "format = 1" and a "[specs]" table with "enabled = true" and "engine = 'probata'"
    And "specs/billing.probata" declares the component "billing", owning "src/billing/", with the rule "refund-what-is-left" verified by the method "unit"
    And the method "unit" runs a runner that passes when "src/billing/refund.txt" holds "ok"
    And the committed test file "tests/refund_test.rs" carries "// spec: billing/refund-what-is-left [unit]"

  @id:validate-lists-what-is-left
  Scenario: Validating a Probata project with nothing recorded
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded under ".probata/ledger"
    When "alondra spec validate --json" runs there
    Then it ends with 1
    And the report has "engine" with "name" "probata" and "version" the version of the Probata library it was built with
    And the report has "status" "pending" and an item with subject "billing/refund-what-is-left" and state "missing"

  @id:run-records-a-pass
  Scenario: Running the pending method records its pass
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded under ".probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And ".probata/ledger/billing/methods/refund-what-is-left/unit.json" holds the current fingerprint of that check with verdict "met"
    And "alondra spec validate --json" then lists only the item of kind "adequate" for "billing/refund-what-is-left"

  @id:failed-run-is-recorded-unmet
  Scenario: A method that fails is recorded as unmet
    Given "src/billing/refund.txt" holds "broken" and nothing is recorded under ".probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 1 and prints the detail the runner gave for "billing/refund-what-is-left"
    And ".probata/ledger/billing/methods/refund-what-is-left/unit.json" holds the current fingerprint of that check with verdict "unmet"
    And "alondra spec validate --json" then still ends with 1 and lists that check of "billing/refund-what-is-left"

  @id:record-adequacy-cleans-the-report
  Scenario: Recording the adequacy judgment leaves nothing to validate
    Given "src/billing/refund.txt" holds "ok" and "alondra spec run billing" ended with 0
    When "alondra spec record billing/refund-what-is-left --kind adequate --verdict met --reasoning 'The test refunds 12 of 12 EUR left' --nearest-wrong 'Refunding 13 EUR'" runs there
    Then it ends with 0 and ".probata/ledger/billing/adequate/refund-what-is-left.json" holds the current adequacy fingerprint with verdict "met"
    And "alondra spec validate --json" then ends with 0 with "status" "clean" and no items

  @id:run-commit-commits-only-the-ledger
  Scenario: Running with --commit commits only what it recorded
    Given "src/billing/refund.txt" holds "ok", nothing is recorded, and "notes.txt" is changed and not committed
    When "alondra spec run billing --commit" runs there
    Then it ends with 0 and the new commit holds exactly ".probata/ledger/billing/methods/refund-what-is-left/unit.json"
    And "notes.txt" is still changed and not committed

  @id:unreadable-spec
  Scenario: A Probata spec that cannot be parsed
    Given "specs/billing.probata" ends inside an unclosed rule block
    When "alondra spec validate --json" runs there
    Then it ends with 2 with "status" "unreadable"
    And its problems name "specs/billing.probata" and the line Probata reports for the error

  @id:merge-driver-joins-probata-entries
  Scenario: The merge driver joins two sides of a Probata ledger file
    Given ours holds the adequacy fingerprint "B" and theirs holds the adequacy fingerprint "C" for "billing/refund-what-is-left", both with verdict "met"
    When "alondra spec merge-ledger <common> <ours> <theirs> .probata/ledger/billing/adequate/refund-what-is-left.json" runs there
    Then it ends with 0 and our file holds the entries for "B" and "C", "B" first

  @id:built-in-only-commands-say-so
  Scenario Outline: A command only Alondra's own engine has
    When "alondra spec <command>" runs there
    Then it ends with 2 with the problem "not_available_for_engine" naming "<command>" and "probata"

    Examples:
      | command             |
      | lint                |
      | replay HEAD~1..HEAD |
      | packet billing      |
