@spec:node-stall.no-carry-on-cards
@decision:no-card-only-asks-to-go-on
Feature: Alondra goes on by itself where the only sensible answer is to go on
  A card whose only answer that moves the task forward is "Carry on" asks the user to do what
  Alondra can do alone. When a session closes, a turn ends with an error, or Claude Code stops
  waiting for a decision, Alondra tells the node to go on by itself. When going on by itself
  keeps failing, the case goes to the orchestrator as a stopped node, and only past the limit of
  stall cases does the task wait for the user, on the card of a node that stopped. A card stays
  only when the user caused the stop or has to fix something outside Alondra.

  @id:service-restart-resumes @unit
  Scenario: The service restarts while a node works
    Given task "t-a" whose node is in the middle of a turn
    When the service restarts, stopping the host of "t-a", and the new service takes the task again
    Then the same session of "t-a" is resumed with a message that starts "Your session was cut off when its host stopped, and Alondra resumed it."
    And no card for the user is opened for "t-a"

  @id:session-keeps-closing-goes-to-the-orchestrator @unit
  Scenario: A resumed session that closes again before it finishes a turn
    Given task "t-a" whose session Alondra resumed after its host ended, with no turn finished since
    When the host of "t-a" ends again
    Then a stall case for the orchestrator is opened for "t-a" with the line "Its session closed again before it finished a turn, so Alondra stopped resuming it."
    And no card for the user is opened for "t-a"

  @id:unresumable-session-goes-to-the-orchestrator @unit
  Scenario: A host that ends mid-turn with no host to take its place
    Given task "t-a" whose node is in the middle of a turn
    When the host of "t-a" ends and no host resumes its session
    Then a stall case for the orchestrator is opened for "t-a" with the line "Its session closed in the middle of its work and no host could resume it."
    And no card for the user is opened for "t-a"

  @id:after-merge-session-goes-to-the-orchestrator @unit
  Scenario: Work after the merge cut by a session that cannot be resumed
    Given task "t-a" whose pull request merged and whose node runs the work it declared after the merge, "release.sh publishes 0.3.0"
    When the host of "t-a" ends and no host resumes its session
    Then a stall case for the orchestrator is opened for "t-a" that quotes "release.sh publishes 0.3.0"
    And no card for the user is opened for "t-a"

  @id:failed-turn-wakes-the-node @unit
  Scenario: A turn that Claude Code ends as failed
    Given task "t-a" whose node is in the middle of a turn
    When Claude Code ends that turn as failed with the code "error_during_execution"
    Then Alondra wakes the node with a message that starts "Your turn ended with an error (`error_during_execution`) and your task is still open."
    And no card for the user is opened for "t-a"

  @id:failed-turns-past-the-wakes-go-to-the-orchestrator @unit
  Scenario: Turns that keep ending as failed
    Given task "t-a" whose node Alondra woke 3 times in a row after turns that ended as failed
    When Claude Code ends the next turn as failed with the code "error_during_execution"
    Then a stall case for the orchestrator is opened for "t-a" with the line "Its turn ended with an error (`error_during_execution`)."
    And no card for the user is opened for "t-a"

  @id:cancelled-decision-goes-on @unit
  Scenario: Claude Code stops waiting for the user's decision
    Given task "t-a" whose node asked the user a question through Claude Code, still unanswered
    When Claude Code stops waiting for that decision and nothing else explains the next step of "t-a"
    Then the question's card is closed
    And the node of "t-a" gets the message "Claude Code stopped waiting for the decision you asked the user for. Go on with your task; if you still need the user's decision, ask it again."
    And no card for the user is opened for "t-a"

  @id:no-history-asks-only-to-go-on @unit
  Scenario: No history leaves a card whose only way forward is to carry on
    Given 256 histories with a fixed seed that mix the user's commands, hosts that die, service restarts and turns that end empty or as failed
    When each history runs to rest
    Then no card for the user was opened at any step whose only option that moves the task forward is "carry_on"

  @id:stored-card-still-answers @unit
  Scenario: A card stored by version 0.3.81 that only asks to go on
    Given task "t-a" waiting on a card "session-ended-t-a-1-5" stored by version 0.3.81 with the options "carry_on" and "cancel_task"
    When the user chooses "carry_on"
    Then the node of "t-a" gets the message "Go on with your task: deliver your result, or ask the user through a card when you need them."
