@spec:spec-cli.run-component
Feature: Running a component's suites skips the ones already validated
  "alondra spec run <component>" runs only the suites of that component whose ledger entry is missing
  or stale, and says of each one already validated at its current fingerprint that it is, without
  running its command. "--suite <id>" does the same for one suite. "--force" runs them all again
  and records the ones that pass. The guides tell a node to run "alondra spec run" without a
  component once, on the commit it hands over, instead of naming components or the component that
  owns the rest of the repository by hand.

  @id:validated-suite-is-skipped @bazel
  Scenario: A suite already validated does not run again
    Given the suite "billing/unit" recorded at its current fingerprint and the suite "billing/contract" never recorded
    When "alondra spec run billing" runs
    Then only the command of "billing/contract" runs
    And it prints "billing/unit: already validated" and "billing/contract: recorded"

  @id:stale-suite-runs @bazel
  Scenario: A suite whose entry is stale runs again
    Given the suite "billing/unit" recorded, and a file "billing" owns changed since
    When "alondra spec run billing" runs and its command ends well
    Then the command of "billing/unit" runs once
    And it prints "billing/unit: recorded" and writes its entry at the current fingerprint

  @id:all-validated-runs-nothing @bazel
  Scenario: A component with every suite validated runs nothing and ends with 0
    Given every suite of "billing" recorded at its current fingerprint
    When "alondra spec run billing" runs
    Then no command runs
    And it prints "billing/unit: already validated" and "billing/contract: already validated"
    And it ends with 0

  @id:one-validated-suite-is-skipped @bazel
  Scenario: Naming one suite already validated runs nothing
    Given the suite "billing/unit" recorded at its current fingerprint
    When "alondra spec run billing --suite unit" runs
    Then no command runs, it prints "billing/unit: already validated" and it ends with 0

  @id:force-runs-again @bazel
  Scenario: --force runs a validated suite again and records it
    Given the suite "billing/unit" recorded at its current fingerprint
    When "alondra spec run billing --force" runs and its command ends well
    Then the command of "billing/unit" runs once
    And it prints "billing/unit: recorded" and writes its entry

  @id:guides-run-pending-once @agent
  Scenario: The guides ask for one run of every suite not validated
    Criteria: they tell it to call spec_run without a component once, on the commit it hands over
    Criteria: no line of them tells it to run the component "legacy" or a list of components one by one before handing work over
    Given the alondra skill, the spec-validation skill and the repository's AGENTS.md and docs/running-tests.md
    When a node reads them
    Then they tell it to call spec_run without a component once, on the commit it hands over
    And no line of them tells it to run the component "legacy" or a list of components one by one before handing work over
