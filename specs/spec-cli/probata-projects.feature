@spec:spec-cli.probata-projects
@decision:probata-is-the-spec-engine
Feature: The spec commands work on a Probata project
  A project whose "alondra.toml" sets "engine = 'probata'" in "[specs]" has its specs read by
  Probata: Gherkin ".feature" files, with its methods and runners in "probata.toml". "alondra spec"
  and "alondra-spec" read, run and record them through the Probata library Alondra is built with,
  and end with the exit codes of today: 0 when everything is valid, 1 when something is left to
  validate, 2 when the specs cannot be read. Probata keeps the ledger in the git ref
  "refs/probata/ledger", outside every branch, and shares it with the remote by itself; "validate"
  brings the remote's copy first, so what it lists never depends on a fetch somebody forgot. A project
  without that key is read by Alondra's own engine, as before.

  Background:
    Given a git checkout whose "alondra.toml" has "format = 1" and a "[specs]" table with "enabled = true" and "engine = 'probata'"
    And "specs/probata.toml" declares the method "unit" and its runner
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "src/billing/refund.rs" carries "// implements: billing/refund-what-is-left"
    And the runner of "unit" passes when "src/billing/refund.txt" holds "ok"
    And the committed test file "tests/refund_test.rs" carries "// spec: billing/refund-what-is-left [unit]"

  @id:validate-lists-what-is-left @unit
  Scenario: Validating a Probata project with nothing recorded
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec validate --json" runs there
    Then it ends with 1
    And the report has "engine" with "name" "probata" and "version" the version of the Probata library it was built with
    And the report has "status" "pending" and an item with subject "billing/refund-what-is-left" and state "missing"

  @id:validate-brings-the-remote-ledger @unit
  Scenario: Validating brings the remote's ledger first
    Given "src/billing/refund.txt" holds "ok" and the clone has no "refs/probata/remotes/origin/ledger"
    And the remote "origin" holds a pass of "billing/refund-what-is-left" in "refs/probata/ledger"
    When "alondra spec validate --json" runs there
    Then the clone holds "refs/probata/remotes/origin/ledger" and the pass counts
    And it ends with 0 with "status" "clean" and no items
    And "origin" is not written and git lists no changed or new file in the checkout

  @id:validate-lists-a-missing-pass-of-the-remote @unit
  Scenario: A pass the remote's ledger lacks is still listed
    Given the remote "origin" holds "refs/probata/ledger" without a pass of "billing/refund-what-is-left"
    When "alondra spec validate --json" runs there
    Then it ends with 1 and lists the check of "billing/refund-what-is-left" as "missing"

  @id:validate-without-the-remote-keeps-going @unit
  Scenario: Validating without reaching the remote lists what the local ledger lacks
    Given the remote "origin" cannot be reached, or "PROBATA_OFFLINE" is "1"
    When "alondra spec validate --json" runs there
    Then it makes no call to the remote when "PROBATA_OFFLINE" is "1" and otherwise writes one line to its error output saying the remote's ledger could not be read
    And it reports only what the ledger of the clone holds, ends with 1 when something is left and never fails for the remote alone

  @id:run-records-a-pass @unit
  Scenario: Running the pending method records its pass
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And "billing/methods/refund-what-is-left/unit.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "met"
    And "alondra spec validate --json" then ends with 0 with "status" "clean" and no items
    And git lists no changed or new file in the checkout

  @id:run-shares-the-ledger @unit
  Scenario: Running shares what it recorded with the remote
    Given "src/billing/refund.txt" holds "ok", nothing is recorded, and the checkout has a remote "origin"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And "refs/probata/ledger" of the remote holds "billing/methods/refund-what-is-left/unit.json"
    And the current branch has no new commit

  @id:run-one-component-runs-only-it @unit
  Scenario: Running one component runs only that component
    Given "specs/shipping/shipping.feature" is the component "shipping" with the scenario "Label carries address" tagged "@unit", and its check is pending
    And "src/billing/refund.txt" holds "ok" and nothing is recorded for "billing"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And "billing/methods/refund-what-is-left/unit.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "met"
    And "refs/probata/ledger" holds nothing of "shipping"
    And "alondra spec validate --json" then still lists "shipping/label-carries-address"

  @id:run-one-component-ends-with-its-own-result @unit
  Scenario: Another component that fails does not change the exit code of running one component
    Given "specs/shipping/shipping.feature" is the component "shipping" with the scenario "Label carries address" tagged "@unit", whose runner fails
    And "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And "refs/probata/ledger" holds nothing of "shipping"

  @id:failed-run-is-recorded-unmet @unit
  Scenario: A method that fails is recorded as unmet
    Given "src/billing/refund.txt" holds "broken" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 1 and prints the detail the runner gave for "billing/refund-what-is-left"
    And "billing/methods/refund-what-is-left/unit.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "unmet"
    And "alondra spec validate --json" then still ends with 1 and lists that check of "billing/refund-what-is-left"

  @id:adequacy-is-answered-not-recorded @unit
  Scenario Outline: The adequacy judgment is answered and not recorded
    Given "src/billing/refund.txt" holds "ok" and "alondra spec run billing" ended with 0
    When "alondra spec record billing/refund-what-is-left --kind adequate --verdict <verdict> --reasoning 'The test refunds 12 of 12 EUR left' --nearest-wrong 'Refunding 13 EUR'" runs there
    Then it ends with <code> and prints the verdict "<verdict>" and that it is not recorded
    And "refs/probata/ledger" is as it was
    And "alondra spec validate --json" then ends with 0 with "status" "clean"

    Examples:
      | verdict | code |
      | met     | 0    |
      | unmet   | 1    |

  @id:record-composition-cleans-the-parent @unit
  Scenario: Recording the composition judgment of a parent rule
    Given "specs/billing/billing.feature" also holds the rule "Refunds" with the scenarios "Refund what is left" and "Refund in full"
    And both scenarios are validated and only the composition of "billing/refunds" is left
    When "alondra spec record billing/refunds --kind composition --verdict met --reasoning 'Both refunds together cover what was paid' --nearest-wrong 'Refunding twice'" runs there
    Then it ends with 0 and "billing/composition/refunds.json" in "refs/probata/ledger" holds the current composition fingerprint with verdict "met"
    And "alondra spec validate --json" then no longer lists "billing/refunds"

  @id:record-a-judged-method @unit
  Scenario Outline: Recording the judgment a method asks of an agent or a person
    Given "specs/probata.toml" declares the method "review" judged by "<by>" and the scenario "Refund what is left" is also tagged "@review"
    And everything else of "billing/refund-what-is-left" is validated
    When "alondra spec record billing/refund-what-is-left --kind judged --method review --by <by> --verdict met --reasoning 'The refund screen shows what is left'" runs there
    Then it ends with 0 and "billing/methods/refund-what-is-left/review.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "met"
    And "alondra spec validate --json" then no longer lists the check "review" of "billing/refund-what-is-left"

    Examples:
      | by     |
      | agent  |
      | person |

  @id:record-keeps-the-model @unit
  Scenario: Recording a judgment keeps the model that judged it
    Given "specs/probata.toml" declares the method "review" judged by "agent" and the scenario "Refund what is left" is also tagged "@review"
    And everything else of "billing/refund-what-is-left" is validated
    When "alondra spec record billing/refund-what-is-left --kind judged --method review --by agent --verdict met --reasoning 'The refund screen shows what is left' --model model-a" runs there
    Then it ends with 0 and "billing/methods/refund-what-is-left/review.json" in "refs/probata/ledger" holds the verdict "met" with the model "model-a"
    And recording it again with "--model model-b" leaves one entry and "alondra spec validate --json" ends with 0 with "status" "clean"

  @id:record-refuses-the-wrong-judge @unit
  Scenario: Recording a judged method with a judge it does not ask for
    Given "specs/probata.toml" declares the method "review" judged by "agent" and the scenario "Refund what is left" is also tagged "@review"
    When "alondra spec record billing/refund-what-is-left --kind judged --method review --by person --verdict met --reasoning 'Looks right'" runs there
    Then it ends with 2 and names "agent", the judge the method asks for
    And nothing is recorded in "refs/probata/ledger"

  @id:record-refuses-hand-written-evidence @unit
  Scenario: Recording with evidence given by hand
    When "alondra spec record billing/refund-what-is-left --kind adequate --verdict met --reasoning 'The test refunds 12 of 12 EUR left' --nearest-wrong 'Refunding 13 EUR' --evidence tests/refund_test.rs" runs there
    Then it ends with 2 and says that Probata takes the evidence from the rule's "Evidence:" patterns
    And nothing is recorded in "refs/probata/ledger"

  @id:run-commit-has-nothing-to-commit @unit
  Scenario: Running with --commit records and commits nothing
    Given "src/billing/refund.txt" holds "ok", nothing is recorded, and "notes.txt" is changed and not committed
    When "alondra spec run billing --commit" runs there
    Then it ends with 0 and says that there is nothing to commit because the ledger is in "refs/probata/ledger"
    And "billing/methods/refund-what-is-left/unit.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "met"
    And the current branch has no new commit
    And "notes.txt" is still changed and not committed

  @id:unreadable-spec @unit
  Scenario: A Probata spec that cannot be read
    Given "specs/billing/billing.feature" holds a scenario with a "When" and no "Then"
    When "alondra spec validate --json" runs there
    Then it ends with 2 with "status" "unreadable"
    And its problems name "specs/billing/billing.feature" and the line Probata reports for the error

  @id:built-in-only-commands-say-so @unit
  Scenario Outline: A command only Alondra's own engine has
    When "alondra spec <command>" runs there
    Then it ends with 2 with the problem "not_available_for_engine" naming "<command>" and "probata"
    And no merge driver is registered in the repository's git configuration

    Examples:
      | command                                      |
      | lint                                         |
      | replay HEAD~1..HEAD                          |
      | packet billing                               |
      | merge-ledger common ours theirs entry.json   |
      | register-merge-driver alondra                |
