@spec:task-flow.suites-before-validation
@decision:spec-engine/suites-pass-before-validation
Feature: Work reaches a validator only with its suites passed on its commit
  A round of validation costs a new agent that judges what is not valid on the commit. A suite
  that fails is something the implementer can see alone, so Alondra opens a round only when every
  suite the spec engine reports on the commit holds a pass at its current fingerprint: the
  implementer ran "alondra spec run" on that commit and committed the entry it wrote. A run that
  fails writes nothing, so a missing or stale entry means the suite failed, was not run, or its
  files changed after the run. Alondra never runs a suite itself; it only reads the commit.
  A suite with a pass at its current fingerprint is valid, so the round does not list it again: the
  validator judges what the spec engine still lists, the judgments (adequate, judged, reference)
  that have no valid result. The same holds for the agent of a task without stages that validates
  its own work.

  @id:refused-while-a-suite-has-no-pass @unit
  Scenario: A suite without a pass on the commit holds the round back
    Given a task in stages whose implementer committed "c1", where the suite "billing/unit" has no ledger entry
    When the implementer calls "ready_for_validation"
    Then it is refused with "suites_not_passed" naming "billing/unit" and the command "alondra spec run"
    And the task has no round of validation and its count of failed rounds is unchanged

  @id:stale-run-is-refused @unit
  Scenario: A pass recorded before the suite's files changed does not count
    Given a task in stages whose commit "c2" changed a file of the suite "billing/unit" after its entry was recorded at the fingerprint of "c1"
    When the implementer calls "ready_for_validation"
    Then it is refused with "suites_not_passed" naming "billing/unit"

  @id:every-suite-named-at-once @unit
  Scenario: Every suite without a pass is named in one refusal
    Given a task in stages whose commit has neither "billing/unit" nor "legacy/all-tests" passed at its current fingerprint
    When the implementer calls "ready_for_validation"
    Then one refusal "suites_not_passed" names "billing/unit" and "legacy/all-tests" and the one command "alondra spec run", with no command per suite
    And its message says to run it on this commit, that it runs every suite not validated and a command several suites share only once, to commit the ledger entries it writes, and that a suite that fails writes no entry

  @id:accepted-with-every-suite-passed @unit
  Scenario: With every suite passed the round opens with only what is not valid
    Given a task in stages whose commit "c3" holds a pass of every suite the spec engine reports at its current fingerprint
    And the adequacy of "billing.refunds/full" has no record
    When the implementer calls "ready_for_validation"
    Then the call is accepted and round 1 opens at "c3"
    And the round lists exactly "billing.refunds/full" as "adequate"

  @id:task-without-stages-too @unit
  Scenario: An agent that validates its own work is held back the same way
    Given a task without stages whose user approved its specs, and a commit where "billing/unit" has no pass
    When its agent calls "ready_for_validation"
    Then it is refused with "suites_not_passed" naming "billing/unit"

  @id:rules-say-it @review
  Scenario: The implementer's rules say to pass the suites first
    Criteria: it says to run "alondra spec run" without a component, which runs every suite not validated and a command several suites share only once, on the commit it hands over, and to commit the entries before "ready_for_validation"
    Criteria: it says that when a scenario clashes with a rule of the repository, or fails in two rounds, the implementer asks for a change of specs with "request_spec_change" or asks the user, instead of trying another way
    Given the rules a node reads in "plugin/skills/alondra/SKILL.md"
    When the part for an implementer is read
    Then it says to run "alondra spec run" without a component, which runs every suite not validated and a command several suites share only once, on the commit it hands over, and to commit the entries before "ready_for_validation"
    And it says that when a scenario clashes with a rule of the repository, or fails in two rounds, the implementer asks for a change of specs with "request_spec_change" or asks the user, instead of trying another way
