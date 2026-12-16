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
    And "specs/billing.probata" declares the component "billing" with the rule "refund-what-is-left" verified by the method "unit"
    And "src/billing/refund.rs" carries "// implements: billing/refund-what-is-left"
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

  @id:run-one-component-runs-only-it
  Scenario: Running one component runs only that component
    Given "specs/shipping.probata" declares the component "shipping" with the rule "label-carries-address" verified by the method "unit", and its check is pending
    And "src/billing/refund.txt" holds "ok" and nothing is recorded for "billing"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And ".probata/ledger/billing/methods/refund-what-is-left/unit.json" holds the current fingerprint of that check with verdict "met"
    And no file exists under ".probata/ledger/shipping"
    And "alondra spec validate --json" then still lists "shipping/label-carries-address"

  @id:run-one-component-ends-with-its-own-result
  Scenario: Another component that fails does not change the exit code of running one component
    Given "specs/shipping.probata" declares the component "shipping" with the rule "label-carries-address" verified by the method "unit", whose runner fails
    And "src/billing/refund.txt" holds "ok" and nothing is recorded under ".probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And no file exists under ".probata/ledger/shipping"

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

  @id:record-composition-cleans-the-parent
  Scenario: Recording the composition judgment of a parent rule
    Given "specs/billing.probata" also declares the rule "refunds" whose children are "refund-what-is-left" and "refund-in-full"
    And both children are validated and only the composition of "billing/refunds" is left
    When "alondra spec record billing/refunds --kind composition --verdict met --reasoning 'Both refunds together cover what was paid' --nearest-wrong 'Refunding twice'" runs there
    Then it ends with 0 and ".probata/ledger/billing/composition/refunds.json" holds the current composition fingerprint with verdict "met"
    And "alondra spec validate --json" then no longer lists "billing/refunds"

  @id:record-a-judged-method
  Scenario Outline: Recording the judgment a method asks of an agent or a person
    Given "specs/billing.probata" declares "method review judged <by>;" and the rule "refund-what-is-left" asks for "review"
    And everything else of "billing/refund-what-is-left" is validated
    When "alondra spec record billing/refund-what-is-left --kind judged --method review --by <by> --verdict met --reasoning 'The refund screen shows what is left'" runs there
    Then it ends with 0 and ".probata/ledger/billing/methods/refund-what-is-left/review.json" holds the current fingerprint of that check with verdict "met"
    And "alondra spec validate --json" then no longer lists the check "review" of "billing/refund-what-is-left"

    Examples:
      | by     |
      | agent  |
      | person |

  @id:record-refuses-the-wrong-judge
  Scenario: Recording a judged method with a judge it does not ask for
    Given "specs/billing.probata" declares "method review judged agent;" and the rule "refund-what-is-left" asks for "review"
    When "alondra spec record billing/refund-what-is-left --kind judged --method review --by person --verdict met --reasoning 'Looks right'" runs there
    Then it ends with 2 and names "agent", the judge the method asks for
    And no file exists under ".probata/ledger/billing/methods/refund-what-is-left" for "review"

  @id:record-refuses-hand-written-evidence
  Scenario: Recording with evidence given by hand
    When "alondra spec record billing/refund-what-is-left --kind adequate --verdict met --reasoning 'The test refunds 12 of 12 EUR left' --nearest-wrong 'Refunding 13 EUR' --evidence tests/refund_test.rs" runs there
    Then it ends with 2 and says that Probata takes the evidence from the rule's "evidence:" patterns
    And nothing is written under ".probata/ledger"

  @id:register-merge-driver-for-probata-ledger
  Scenario: Registering the merge driver in a Probata project
    Given a program that answers "spec merge-ledger"
    When "alondra spec register-merge-driver <program>" runs there
    Then it ends with 0 and "merge.alondra-ledger.driver" in the repository's git configuration holds "<program> spec merge-ledger %O %A %B %P"
    And ".gitattributes" holds ".probata/ledger/** merge=alondra-ledger"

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
