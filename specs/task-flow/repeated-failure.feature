@spec:validation-verdicts.repeated-failure
@decision:stage-handover/a-scenario-failing-twice-needs-a-spec-change-or-an-answer
Feature: A scenario that failed in two rounds goes back only after a change of specs or an answer
  Once a validator finds the same scenario unmet in two rounds of a task, trying a third way blind
  wastes another round: the scenario often asks for something a rule of the repository forbids.
  Alondra then refuses "ready_for_validation" until the implementer, after the later of those
  rounds, either asked for a change of specs that the user already decided (approved or not) or
  asked the user a question the user answered. Only scenarios count (adequate and judged); suites
  are held back by their own rule, before any round.

  @id:refused-after-two-failed-rounds @unit
  Scenario: The same scenario unmet in two rounds holds the next round back
    Given a task in stages whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    And since round 2 ended its implementer neither asked for a change of specs nor got an answer from the user
    When the implementer calls "ready_for_validation"
    Then it is refused with "repeated_failure" naming "billing.refunds/full", rounds 1 and 2, "request_spec_change" and "ask"
    And the task has exactly two rounds of validation

  @id:decided-spec-change-lets-it-through @unit
  Scenario Outline: A change of specs the user decided lets the work go back
    Given a task in stages whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    And after round 2 its implementer asked for a change of specs that the user <decision>
    When the implementer calls "ready_for_validation"
    Then the call is accepted and round 3 opens

    Examples:
      | decision |
      | approved |
      | declined |

  @id:answered-question-lets-it-through @unit
  Scenario: An answer of the user lets the work go back
    Given a task in stages whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    And after round 2 its implementer asked the user a question and the user answered it
    When the implementer calls "ready_for_validation"
    Then the call is accepted and round 3 opens

  @id:unanswered-question-holds @unit
  Scenario: A question the user has not answered yet does not
    Given a task in stages whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    And after round 2 its implementer asked the user a question that is still open
    When the implementer calls "ready_for_validation"
    Then it is refused with "repeated_failure" naming "billing.refunds/full"

  @id:answer-before-the-second-failure-does-not-count @unit
  Scenario: An answer given before the second failure does not count
    Given a task in stages whose user answered a question of its implementer between rounds 1 and 2
    And whose validator ended rounds 1 and 2 as failed with "billing.refunds/full" unmet in both
    When the implementer calls "ready_for_validation"
    Then it is refused with "repeated_failure" naming "billing.refunds/full"

  @id:different-scenarios-do-not-add-up @unit
  Scenario: Two different scenarios that each failed once
    Given a task in stages whose validator ended round 1 as failed with "billing.refunds/full" unmet and round 2 as failed with "billing.partial/part" unmet
    When the implementer calls "ready_for_validation" on a commit with every suite passed
    Then the call is accepted and round 3 opens

  @id:rounds-saved-before-count @unit
  Scenario: Rounds saved by an earlier build count the same
    Given a task whose two failed rounds with "billing.refunds/full" unmet were saved before this rule existed
    When Alondra starts and the implementer calls "ready_for_validation"
    Then it is refused with "repeated_failure" naming "billing.refunds/full"
