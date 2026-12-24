@spec:stage-handover.repeated-failure
@decision:a-scenario-failing-twice-needs-a-spec-change-or-an-answer
Feature: The implementer is told when to stop trying and ask
  The packet of an implementer whose work came back says what to do before trying again: pass
  the suites on the commit it hands over, and when a scenario clashes with a rule of the
  repository or failed in two rounds, ask for a change of specs or ask the user.

  @id:second-failure-named @unit
  Scenario: A scenario unmet in two rounds is named with the way out
    Given a task in stages whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    When the task hands over to its implementer
    Then the implementer's packet says "billing.refunds/full" failed in rounds 1 and 2
    And it says "ready_for_validation" is refused until it asks for a change of specs with "request_spec_change" or asks the user with "ask"

  @id:rule-clash-says-ask @unit
  Scenario: Every packet of work sent back says what to do when a scenario clashes with a rule
    Given a task in stages whose validator ended round 1 as failed
    When the task hands over to its implementer
    Then the packet says that when a scenario asks for something a rule of the repository forbids, the implementer calls "request_spec_change" or asks the user instead of trying another way

  @id:suites-before-asking @unit
  Scenario: The packet says to pass the suites before asking for validation
    Given a task in stages whose validator ended round 1 as failed
    When the task hands over to its implementer
    Then the packet says to run "alondra spec run" without a component on the final commit, and to commit the entries before "ready_for_validation"
    And no line of it tells the implementer to run "alondra spec run legacy" or a list of components one by one
