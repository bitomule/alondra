@spec:spec-cli.run-pending
@decision:engine-never-runs-anything
@decision:suite-level-pass
Feature: One command runs every suite that is not validated
  "alondra spec run" without a component runs every suite whose ledger entry is missing or stale,
  records each that passed and prints one line per suite, with the output of the ones that failed.
  Each suite runs its own command, one after another, and takes the verdict of that command alone.
  With "--commit" it commits the ledger entries it wrote, and only them, and pushes that commit
  when the branch's upstream is the branch of the same name on a remote.

  @id:runs-only-what-is-not-validated
  Scenario: Only the suites not validated run
    Given the suite "billing/unit" recorded at its current fingerprint and the suite "billing/contract" never recorded
    When "alondra spec run" runs without a component
    Then only the command of "billing/contract" runs
    And it prints "billing/contract: met" and writes the entry of that suite

  @id:each-suite-runs-its-own-command
  Scenario: Every suite not validated runs its own command, one after another
    Given two suites not validated, "billing/one" whose command ends well and "billing/two" whose command fails
    When "alondra spec run" runs without a component
    Then the command of "billing/one" runs, then the command of "billing/two", each once and alone
    And it prints "billing/one: met" and writes its entry, and prints "billing/two: unmet" with what its own command printed and writes no entry for it
    And it ends with 1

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
