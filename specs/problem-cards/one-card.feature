@spec:problem-cards.one-card
Feature: One breakdown of a task leaves one card
  A task that stops and, from the same breakdown, cannot start either leaves the user one
  card, the one that says why it cannot start, never two cards about the same task.

  @id:start-problem-replaces-stopped-card
  Scenario: A card that the task cannot start replaces the card that its session stopped
    Given a task with an open card saying its session could not be resumed
    When Alondra raises the card saying its validator does not start
    Then the task has exactly one open problem card, the one about the validator
    And the card about the session is closed without answering it

  @id:stopped-card-after-start-problem
  Scenario: A task that cannot start gets no second card when its host ends
    Given a task with an open card saying its validator does not start
    When its host ends
    Then the task still has exactly one open problem card, the one about the validator

  @id:answer-covers-both
  Scenario: Answering the one card moves the task on
    Given a task whose session stopped and whose validator did not start, shown as one card
    When the user presses "Try again"
    Then Alondra starts the validator once more and the task has no open problem card
