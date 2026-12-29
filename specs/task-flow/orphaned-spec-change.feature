@spec:spec-decisions.orphaned-spec-change
Feature: A proposed change of specs whose card closed unanswered never blocks the task
  A change of the specs the author drafted waits for the user on its card. If that card is
  closed without an answer, nobody can decide the change any more, so it must not hold the
  task back: when the agent asks for a change of specs again, the orphaned one is dropped as
  rejected and the new request opens as usual.

  @id:asking-again-drops-the-orphan @unit
  Scenario: Asking again after the card closed unanswered
    Given a task with approved specs and a proposed change "a1" whose card was closed without an answer
    When the agent asks for a change of the specs with the reason "A refund of zero is still not covered"
    Then the change "a1" is rejected
    And a new change "a2" waits for the author to draft it

  @id:a-live-card-still-blocks @unit
  Scenario: A change whose card still waits for the user
    Given a task with approved specs and a proposed change "a1" whose card waits for the user
    When the agent asks for a change of the specs
    Then the request is refused with "spec_change_pending"
