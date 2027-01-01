@spec:spec-cli.run-pending
@decision:spec-engine/engine-never-runs-anything
@decision:spec-engine/suite-level-pass
@decision:same-command-runs-once @bazel
Feature: One command runs every suite that is not validated
  "alondra spec run" without a component runs every suite whose ledger entry is missing or stale,
  records each that passed and prints one line per suite, with the output of the ones that failed.
  Each distinct command runs once, one after another: suites whose commands are exactly the same
  list of arguments share one run and each takes its verdict, and a suite whose command differs in
  any argument runs alone.
  The commands of the suites of the component that owns the rest of the repository run after every
  other one, so that a check of the whole repository among them finds the entries this same run
  recorded.
  With "--commit" it commits the ledger entries it wrote, and only them, and pushes that commit
  when the branch's upstream is the branch of the same name on a remote.

  @id:runs-only-what-is-not-validated
  Scenario: Only the suites not validated run
    Given the suite "billing/unit" recorded at its current fingerprint and the suite "billing/contract" never recorded
    When "alondra spec run" runs without a component
    Then only the command of "billing/contract" runs
    And it prints "billing/contract: met" and writes the entry of that suite

  @id:stale-suite-runs
  Scenario: A suite whose entry is stale runs again
    Given the suite "billing/unit" recorded, and a file "billing" owns changed since
    When "alondra spec run" runs without a component and the command of "billing/unit" ends well
    Then that command runs once
    And it prints "billing/unit: met" and writes its entry at the current fingerprint

  @id:each-suite-runs-its-own-command
  Scenario: Every suite not validated runs its own command, one after another
    Given two suites not validated, "billing/one" whose command ends well and "billing/two" whose command fails
    When "alondra spec run" runs without a component
    Then the command of "billing/one" runs, then the command of "billing/two", each once and alone
    And it prints "billing/one: met" and writes its entry, and prints "billing/two: unmet" with what its own command printed and writes no entry for it
    And it ends with 1

  @id:rest-owner-runs-last
  Scenario: The component that owns the rest of the repository runs last
    Given the suites "all/tests" and "billing/unit" not validated, where the component "all" has "owns_rest = true" and the command of "all/tests" ends well only when the ledger entry of "billing/unit" is written
    When "alondra spec run" runs without a component
    Then the command of "billing/unit" runs and its entry is written before the command of "all/tests" runs
    And it prints "billing/unit: met" and "all/tests: met" and writes both entries
    And it ends with 0

  @id:shared-command-of-the-rest-owner-runs-last
  Scenario: A command the owner of the rest shares runs last
    Given the suites "all/tests" and "accounts/unit" with the same command, and "billing/unit" with another, all not validated, where the component "all" has "owns_rest = true"
    When the runs of "alondra spec run" without a component are planned
    Then the command of "billing/unit" comes first
    And the command "all/tests" shares with "accounts/unit" comes after it, once for both

  @id:same-command-runs-once
  Scenario: Suites with exactly the same command share one run
    Given three suites not validated: "billing/unit" and "accounts/unit" whose commands are the same list of arguments, and "billing/contract" whose command is that list with one more argument
    When "alondra spec run" runs without a component
    Then the shared command runs once and the command of "billing/contract" runs once
    And it prints "accounts/unit: met" and "billing/unit: met" and writes the entry of each suite at that suite's own fingerprint

  @id:shared-command-failure-printed-once
  Scenario: A shared command that fails is reported for each suite and printed once
    Given "billing/unit" and "accounts/unit" not validated, with the same command, which fails
    When "alondra spec run" runs without a component
    Then it prints "accounts/unit: unmet" and "billing/unit: unmet", followed once by what the command printed
    And it writes no entry and ends with 1

  @id:shared-command-takes-the-longest-limit
  Scenario: A shared command runs with the longest time limit of its suites
    Given "billing/unit" with a time limit of 10 minutes and "accounts/unit" with 30 minutes, both with the same command
    When the runs of "alondra spec run" without a component are planned
    Then the one run of that command has a time limit of 30 minutes

  @id:commit-holds-only-the-ledger
  Scenario: Committing what it wrote
    Given a git checkout with a suite not validated and another file changed and staged
    When "alondra spec run --commit" runs and the suite passes
    Then one new commit holds exactly the ledger entry it wrote
    And the other file stays changed and staged, out of that commit

  @id:commit-pushes-to-the-same-branch
  Scenario Outline: Pushing the commit of the ledger
    Given a branch "work" whose upstream is <upstream>
    When "alondra spec run --commit" records a suite
    Then <where>

    Examples:
      | upstream                     | where                                            |
      | "work" on the remote origin  | the branch "work" of origin holds the new commit |
      | "main" on the remote origin  | nothing is pushed and origin keeps its branches  |
