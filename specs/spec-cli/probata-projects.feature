@spec:spec-cli.probata-projects
@decision:probata-is-the-spec-engine @bazel
Feature: The spec commands work on a Probata project
  A project whose "alondra.toml" sets "engine = 'probata'" in "[specs]" has its specs read by
  Probata: Gherkin ".feature" files, with its runners in "probata.toml". "alondra spec"
  and "alondra-spec" read and run them, and the tool record_validation records their judgments,
  through the Probata library Alondra is built with. The commands end with the exit codes of today:
  0 when everything is valid, 1 when something is left to
  validate, 2 when the specs cannot be read. Probata keeps the ledger in the git ref
  "refs/probata/ledger", outside every branch, and shares it with the remote by itself; "validate"
  brings the remote's copy first, so what it lists never depends on a fetch somebody forgot. With
  Probata 0.14 a rule with a test is proved by one green run of every test of the project at the
  content of the checkout, named "complete": the ledger keeps one line per run, and a run of one
  component records nothing. A project without that key is read by Alondra's own engine, as before.

  Background:
    Given a git checkout whose "alondra.toml" has "format = 1" and a "[specs]" table with "enabled = true" and "engine = 'probata'"
    And "specs/probata.toml" declares the runner "unit"
    And "specs/billing/billing.feature" is the component "billing" with the scenario "Refund what is left" tagged "@unit"
    And "src/billing/refund.rs" carries "// implements: billing/refund-what-is-left"
    And the runner of "unit" passes when "src/billing/refund.txt" holds "ok"
    And the committed test file "tests/refund_test.rs" carries "// spec: billing/refund-what-is-left"

  @id:validate-lists-what-is-left
  Scenario: Validating a Probata project with nothing recorded
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec validate --json" runs there
    Then it ends with 1
    And the report has "engine" with "name" "probata" and "version" the version of the Probata library it was built with
    And the report has "status" "pending" and exactly one item, of kind "run" with subject "complete" and state "missing"

  @id:validate-brings-the-remote-ledger
  Scenario: Validating brings the remote's ledger first
    Given "src/billing/refund.txt" holds "ok" and the clone has no "refs/probata/remotes/origin/ledger"
    And the remote "origin" holds in "refs/probata/ledger" a green run of every test at the content of the checkout
    When "alondra spec validate --json" runs there
    Then the clone holds "refs/probata/remotes/origin/ledger" and the pass counts
    And it ends with 0 with "status" "clean" and no items
    And "origin" is not written and git lists no changed or new file in the checkout

  @id:validate-lists-a-missing-pass-of-the-remote
  Scenario: A pass the remote's ledger lacks is still listed
    Given the remote "origin" holds in "refs/probata/ledger" a green run of an earlier content only
    When "alondra spec validate --json" runs there
    Then it ends with 1 and lists the run "complete" as "missing"

  @id:validate-without-the-remote-keeps-going
  Scenario: Validating without reaching the remote lists what the local ledger lacks
    Given the remote "origin" cannot be reached, or "PROBATA_OFFLINE" is "1"
    When "alondra spec validate --json" runs there
    Then it makes no call to the remote when "PROBATA_OFFLINE" is "1" and otherwise writes one line to its error output saying the remote's ledger could not be read
    And it reports only what the ledger of the clone holds, ends with 1 when something is left and never fails for the remote alone

  @id:run-records-a-pass
  Scenario: Running every test records one line for the run
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run" runs there
    Then it ends with 0
    And "refs/probata/ledger" holds one line, the content the run passed at
    And "alondra spec validate --json" then ends with 0 with "status" "clean" and no items
    And git lists no changed or new file in the checkout

  Scenario: The standalone program reads and runs a Probata project too
    Given "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra-spec run billing" runs there
    Then it ends with 0 and the line of "billing" in "refs/probata/ledger" holds the current fingerprint of that component
    And "alondra-spec validate --json" then ends with 0 with "engine" named "probata", "status" "clean" and no items

  @id:run-shares-the-ledger
  Scenario: Running shares what it recorded with the remote
    Given "src/billing/refund.txt" holds "ok", nothing is recorded, and the checkout has a remote "origin"
    When "alondra spec run" runs there
    Then it ends with 0
    And "refs/probata/ledger" of the remote holds the line of that run
    And the current branch has no new commit

  @id:run-one-component-runs-only-it
  Scenario: Running one component runs only that component and records nothing
    Given "specs/shipping/shipping.feature" is the component "shipping" with the scenario "Label carries address" tagged "@unit"
    And "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0 and runs only the test of "billing/refund-what-is-left"
    And "refs/probata/ledger" holds nothing, because only a run of every test is recorded
    And "alondra spec validate --json" then still lists the run "complete" as "missing"

  @id:run-one-component-ends-with-its-own-result
  Scenario: Another component that fails does not change the exit code of running one component
    Given "specs/shipping/shipping.feature" is the component "shipping" with the scenario "Label carries address" tagged "@unit", whose runner fails
    And "src/billing/refund.txt" holds "ok" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run billing" runs there
    Then it ends with 0
    And "alondra spec run" then ends with 1 and records nothing, because the test of "shipping" fails

  @id:failed-run-is-recorded-unmet
  Scenario: A test that fails stays in this clone and is listed as unmet
    Given "src/billing/refund.txt" holds "broken" and nothing is recorded in "refs/probata/ledger"
    When "alondra spec run" runs there
    Then it ends with 1 and prints the detail the runner gave for "billing/refund-what-is-left"
    And "refs/probata/ledger" holds nothing
    And "alondra spec validate --json" then still ends with 1 and lists that check of "billing/refund-what-is-left" as "unmet"

  @id:adequacy-is-answered-not-recorded
  Scenario Outline: The adequacy judgment is answered and not recorded
    Given "src/billing/refund.txt" holds "ok" and "alondra spec run" ended with 0
    When record_validation writes "billing/refund-what-is-left" as "adequate" with the verdict "<verdict>", its reasoning and its nearest wrong there
    Then it answers with the verdict "<verdict>" and that it is not recorded
    And "refs/probata/ledger" is as it was
    And "alondra spec validate --json" then ends with 0 with "status" "clean"

    Examples:
      | verdict |
      | met     |
      | unmet   |

  @id:a-parent-asks-for-no-composition
  Scenario: A parent rule asks for no review of its children
    Given "specs/billing/billing.feature" also holds the rule "Refunds" with the scenarios "Refund what is left" and "Refund in full"
    When "alondra spec run" ends green
    Then "alondra spec validate --json" ends with 0 with "status" "clean"
    And "refs/probata/ledger" holds no composition of "billing/refunds"

  @id:record-a-judged-method
  Scenario: Recording the judgment a rule asks of an agent
    Given the scenario "Refund what is left" is also tagged "@agent"
    And everything else of "billing/refund-what-is-left" is validated
    When record_validation writes "billing/refund-what-is-left [agent]" as "judged" with the verdict "met" and its reasoning there
    Then "billing/methods/refund-what-is-left/agent.json" in "refs/probata/ledger" holds the current fingerprint of that check with verdict "met"
    And "alondra spec validate --json" then no longer lists the check "agent" of "billing/refund-what-is-left"

  @id:record-refuses-the-wrong-judge
  Scenario: An agent's judgment of a rule a person judges is not written
    Given the scenario "Refund what is left" is also tagged "@person"
    When record_validation writes "billing/refund-what-is-left [person]" as "judged" with the verdict "met" and its reasoning there
    Then it answers that nothing was written and names "person", the judge the rule asks for
    And nothing is recorded in "refs/probata/ledger"

  @id:run-commit-has-nothing-to-commit
  Scenario: Running with --commit records and commits nothing
    Given "src/billing/refund.txt" holds "ok", nothing is recorded, and "notes.txt" is changed and not committed
    When "alondra spec run --commit" runs there
    Then it ends with 0 and says that there is nothing to commit because the ledger is in "refs/probata/ledger"
    And "refs/probata/ledger" holds the line of that run
    And the current branch has no new commit
    And "notes.txt" is still changed and not committed

  @id:unreadable-spec
  Scenario: A Probata spec that cannot be read
    Given "specs/billing/billing.feature" holds a scenario with a "When" and no "Then"
    When "alondra spec validate --json" runs there
    Then it ends with 2 with "status" "unreadable"
    And its problems name "specs/billing/billing.feature" and the line Probata reports for the error

  @id:built-in-only-commands-say-so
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
