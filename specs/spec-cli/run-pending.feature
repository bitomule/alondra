@spec:spec-cli.run-pending
@decision:engine-never-runs-anything
@decision:suite-level-pass
Feature: One command runs every suite that is not validated
  "alondra spec run" without a component runs every suite whose ledger entry is missing or stale,
  records each that passed and prints one line per suite, with the output of the ones that failed.
  A project may let suites run together: each prefix in "merge_runs" of "alondra.toml" joins the
  suites whose commands are that prefix followed only by targets (no argument that starts with
  "-") into one command, the prefix followed by each target once. A suite is only ever recorded by
  the end of a command that ran it: when a joined command does not end well, each of its suites
  runs again alone and takes the verdict of its own command. With "--commit" it commits the ledger
  entries it wrote, and only them, and pushes that commit when the branch's upstream is the branch
  of the same name on a remote.

  @id:runs-only-what-is-not-validated
  Scenario: Only the suites not validated run
    Given the suite "billing/unit" recorded at its current fingerprint and the suite "billing/contract" never recorded
    When "alondra spec run" runs without a component
    Then only the command of "billing/contract" runs
    And it prints "billing/contract: met" and writes the entry of that suite

  @id:joins-commands-with-a-declared-prefix
  Scenario: Suites whose commands share a declared prefix run as one command
    Given "merge_runs" holds the prefix P and three suites not validated, whose commands are P "a", P "b" "a" and P "--flag" "c"
    When "alondra spec run" runs without a component
    Then one command P "a" "b" runs for the first two and the third runs its own command
    And it prints one line "<component>/<suite>: met" for each of the three and writes the entry of each

  @id:failed-joined-command-runs-each-alone
  Scenario: A joined command that fails runs each of its suites again alone
    Given "merge_runs" holds the prefix P and two suites not validated, P "a" and P "fail-b", where the target "fail-b" fails
    When "alondra spec run" runs without a component
    Then after the joined command fails, P "a" and P "fail-b" each run alone
    And it prints "billing/one: met" and writes its entry, and prints "billing/two: unmet" with what its own command printed and writes no entry for it
    And it ends with 1

  @id:no-prefix-runs-each-alone
  Scenario: Without merge_runs every suite runs its own command
    Given no "merge_runs" and two suites not validated with the commands P "a" and P "b"
    When "alondra spec run" runs without a component
    Then P "a" and P "b" each run once, alone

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
