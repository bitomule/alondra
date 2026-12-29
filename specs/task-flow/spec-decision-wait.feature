@spec:spec-decisions.spec-decision-wait
@decision:a-spec-decision-is-a-wait-for-the-user
Feature: A decision on the specs the user has still to make is a wait for the user
  A card on the specs of a task (a change of its approved specs, a decision proposed for
  them, or the question of how to go on after its validation could not succeed) is the user's
  decision, like a question of the task's agent or its plan. While one is open the task waits
  for the user: an agent that ends its turn is not woken and no case is opened for the
  orchestrator, and nobody needs another card to record that wait. Neither the agent nor the
  orchestrator may add one: a blocking question or request of the agent to the user, and a
  problem the orchestrator raises about the task, are refused when they are sent, never
  withdrawn later. Its open pull request is neither delivered nor sent back to the agent
  meanwhile. When the user decides, the agent is told and goes on. Everything happens on
  events: nothing is decided by time.

  @id:waits-for-the-user @bazel
  Scenario Outline: A turn that ends behind an open card on the specs waits for the user
    Given a task with its pull request #7 registered and not presented
    And <card> waits for the user
    When the turn of <agent> ends with nothing of its own running
    Then the task waits for the user on that card and reads as waiting for the user
    And the agent is not woken and is told nothing
    And no case about the task is opened for the orchestrator
    And the agent's host may close while its session waits for its next input

    Examples:
      | card                                                            | agent                                       |
      | the change of the specs its agent drafted with "propose_amendment" | the agent of a task without stages          |
      | the change of the specs its author drafted                      | the implementer of a task in stages         |
      | the decision it proposed with "propose_decision"               | the agent of a task without stages          |
      | the card asking how to go on after its validation ran out       | the agent of a task without stages          |

  @id:author-hands-over @bazel
  Scenario: The author that drafted the change hands the task over without being woken
    Given a task in stages whose implementer asked for a change of the specs
    And whose author drafted it with "propose_amendment", so the change's card waits for the user
    When the author's turn ends with nothing of its own running
    Then the author is not woken and the only input waiting is the one for the implementer that takes over
    And no case about the task is opened for the orchestrator
    And the task reads as waiting for the user while the handover closes the author's host

  @id:decided-goes-on @bazel
  Scenario Outline: The user's decision reaches the agent and it goes on
    Given a task whose agent's turn ended waiting for the change of the specs on its card
    And the task already had 2 cases about a stopped node
    When the user chooses "<choice>" on that card
    Then the agent is told <told>
    And the task no longer waits and its agent's next turn starts with that
    And the task's count of cases about a stopped node is 0

    Examples:
      | choice  | told                                                        |
      | Reject  | that the approved specs stay as they are, with the user's words |
      | Approve | to commit the approved files once Alondra wrote them        |

  @id:refused-at-origin @bazel
  Scenario: No second card for the same wait
    Given a task whose change of the specs waits for the user on its card
    When its agent asks the user a blocking question
    Then the question is refused with "spec_decision_open" and nothing is sent to the user
    And the refusal says the task already waits for the user's decision on its specs and to ask anything else without blocking

  @id:refused-at-origin-2 @bazel
  Scenario: No second card for the same wait (2)
    Given a task whose change of the specs waits for the user on its card
    And its agent asks the user a blocking question
    And the question is refused with "spec_decision_open" and nothing is sent to the user
    And the refusal says the task already waits for the user's decision on its specs and to ask anything else without blocking
    When its agent asks the user a question that does not block
    Then the question reaches the user as usual

  @id:refused-at-origin-3 @bazel
  Scenario: No second card for the same wait (3)
    Given a task whose change of the specs waits for the user on its card
    And its agent asks the user a blocking question
    And the question is refused with "spec_decision_open" and nothing is sent to the user
    And the refusal says the task already waits for the user's decision on its specs and to ask anything else without blocking
    And its agent asks the user a question that does not block
    And the question reaches the user as usual
    When the orchestrator raises a problem about the task
    Then the problem is refused with "spec_decision_open" and nothing is sent to the user
    And no card about the task is withdrawn

  @id:no-delivery-while-waiting @bazel
  Scenario: The open pull request is neither delivered nor sent back while the change waits
    Given a task without stages with its pull request #7 registered and not presented
    And its branch holds the spec files of the change its agent drafted, which waits for the user on its card
    When its agent presents the pull request
    Then the delivery is refused with "spec_change_open", never with "specs_differ"

  @id:no-delivery-while-waiting-2 @bazel
  Scenario: The open pull request is neither delivered nor sent back while the change waits (2)
    Given a task without stages with its pull request #7 registered and not presented
    And its branch holds the spec files of the change its agent drafted, which waits for the user on its card
    And its agent presents the pull request
    And the delivery is refused with "spec_change_open", never with "specs_differ"
    When Alondra delivers the pull request for its agent
    Then Alondra does not deliver the pull request and nothing reaches the user
    And the agent is told nothing and no case about the task is opened for the orchestrator
    And the task still waits for the user on that card

  @id:withdrawn-lapses @bazel
  Scenario: A card on the specs withdrawn unanswered ends the wait like any other
    Given a task whose agent's turn ended waiting for the change of the specs on its card
    When that card is withdrawn without an answer
    Then the turn counts as empty after all
    And the agent is woken with the reminder of an empty turn, as when a question of its own is withdrawn unanswered

  @id:stored-duplicate @bazel
  Scenario: A task that already holds a question repeating the wait
    Given a task stored before this change whose change of the specs waits for the user on its card
    And whose agent's blocking question to the user about that same wait is open
    When the agent's turn ends with nothing of its own running
    Then the task waits for the user and the agent is not woken
    And both cards stay open until the user answers each of them

  @id:stored-duplicate-2 @bazel
  Scenario: A task that already holds a question repeating the wait (2)
    Given a task stored before this change whose change of the specs waits for the user on its card
    And whose agent's blocking question to the user about that same wait is open
    And the agent's turn ends with nothing of its own running
    And the task waits for the user and the agent is not woken
    And both cards stay open until the user answers each of them
    When the user decides on the change of the specs
    Then the agent is told and goes on

  @id:rules-never-ask-to-record-the-wait @agent
  Scenario: The agents' rules never ask for a card to record a wait
    Criteria: they say the open card already is the wait
    Criteria: neither tells an agent to ask the user again about it, nor the orchestrator to raise a problem or open a case about it
    Criteria: both say a change of the specs is decided only on its card: neither the node nor the orchestrator asks the user about it any other way, before or after the user decides, and Alondra tells the agent the decision
    Given the skill of the orchestrator and the skill of a node
    When they say what to do about a task whose decision on the specs waits for the user
    Then they say the open card already is the wait
    And neither tells an agent to ask the user again about it, nor the orchestrator to raise a problem or open a case about it
    And both say a change of the specs is decided only on its card: neither the node nor the orchestrator asks the user about it any other way, before or after the user decides, and Alondra tells the agent the decision
