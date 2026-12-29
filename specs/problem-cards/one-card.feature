@spec:problem-cards.one-card
Feature: One breakdown of a task leaves one card
  A task that stops and, from the same breakdown, cannot start either leaves the user one
  card, the one that says why it cannot start, never two cards about the same task. The card
  about the stopped session is folded into it while it is open: the task's records still hold
  it, and it closes by itself when a host runs the task again.

  @id:start-problem-replaces-stopped-card @bazel
  Scenario: A card that the task cannot start stands for the card that its session stopped
    Given a task with an open card saying its session could not be resumed
    When Alondra raises the card saying its validator does not start
    Then the user sees exactly one problem card, the one about the validator
    And the card about the session is folded into it and not shown

  @id:stopped-card-after-start-problem @bazel
  Scenario: A task that cannot start gets no second card when its host ends
    Given a task with an open card saying its validator does not start
    When its host ends
    Then the user still sees exactly one problem card, the one about the validator

  @id:answer-covers-both @bazel
  Scenario: Answering the one card makes the next agent start again
    Given a task whose session stopped and whose next agent, its implementer or its validator, did not start, shown as one card
    When the user presses "Try again"
    Then Alondra tries to start that agent once more, its tries counted from none
    And the card about the stopped session is the only one left for the task

  @id:folded-card-closes-with-a-host @agent
  Scenario: A host that runs the task closes the card about the stopped session
    Criteria: the card about the stopped session closes by itself
    Given a task whose card about the stopped session came back after the user pressed "Try again"
    When a host runs the task again
    Then the card about the stopped session closes by itself
