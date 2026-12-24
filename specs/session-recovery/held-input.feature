@spec:session-recovery.held-input
@decision:a-new-session-resolves-its-model-in-the-catalog-of-now
Feature: An input held behind the user's answer is the user's step and never ends a host
  When a node's turn ends on a blocking question to the user, the gate gives its task no slot
  until the user answers, so a message that reaches the node meanwhile, from the orchestrator or
  from Alondra, waits and goes with the answer. That wait is the user's: the task reads as waiting
  for the user, not as Alondra delivering, and the watch that gives up a host that wrote nothing
  for an input it was handed never takes this host for a hung one. No failure is counted and the
  session is never replaced for it.

  @id:input-behind-a-users-answer @unit
  Scenario: An input held behind the user's answer waits for the user and never ends the host
    Given task "t1" whose turn ended on its blocking question "q1" to the user, with its host alive
    When the orchestrator tells "t1" "Your suggestion is a new task" before the user answers "q1"
    Then the input waits and "t1" owes the user, not Alondra
    And after 1 hour its host is still alive and 0 failures in a row are counted
    And once the user answers "q1", the host of "t1" gets the answer and "Your suggestion is a new task"
