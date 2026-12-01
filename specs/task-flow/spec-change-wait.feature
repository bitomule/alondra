@spec:task-flow.spec-change-wait
Feature: A change of the specs that waits for the user counts as a wait
  If the agent of a task needs the approved specs changed, the change is drafted and the
  user decides it on its own card; the agent carries on meanwhile with what does not depend
  on it, and has nothing else to do when it does not. A turn of the agent that ends while
  that card waits for the user is not an empty turn: the agent waits on the user's decision
  as it waits on an open question or on other tasks, so Alondra neither wakes it with what
  it did not do nor opens a case for the orchestrator. Once the user decides, the agent is
  told the decision, as it always was. A change nobody has drafted yet is not a wait: the
  agent owes the draft, so a turn that ends before it is empty as before.

  @id:turn-end-waits-for-the-decision
  Scenario: A turn that ends while the user decides the change is not empty
    Given a task whose agent asked for a change of its approved specs and drafted it
    And the user has not decided the change's card
    When the agent's turn ends with nothing else that explains its next step
    Then the agent is not woken and no case opens for the orchestrator
    And the task waits on the change's card for the user
    And the same holds for every later turn of the agent that ends while the card is open

  @id:undrafted-change-is-no-wait
  Scenario: A change nobody drafted yet is not a wait
    Given a task whose agent asked for a change of its approved specs and has not drafted it
    When the agent's turn ends with nothing else that explains its next step
    Then the agent is woken, as for any empty turn

  @id:decision-reaches-the-agent
  Scenario Outline: The user's decision ends the wait and reaches the agent
    Given a task whose agent ended its turn waiting for the user to decide a change of its specs
    When the user <decides>
    Then the agent is told the decision, with what the user wrote
    And the task no longer waits and the agent's next turn starts with that decision

    Examples:
      | decides                          |
      | approves the change              |
      | keeps the specs as they are      |
