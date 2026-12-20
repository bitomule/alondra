@spec:usage-hold.cancelled-move
Feature: A move to another account ends with its task, and an ended task is never taken over
  A task can be cancelled while a move to another account is under way, even after the move
  admitted the node that was to go on on the other account. The move then ends as aborted the
  next time Alondra looks at it: no host starts or is taken over for the task, and nothing of the
  move is left to look at again. A move an older version left under way for a task already
  cancelled ends the same way after Alondra starts. A takeover asked for a task that already ended
  does nothing and records nothing: an ended task has no host to take over. A takeover that cannot
  run never asks again by itself, so no failure of a cancelled task repeats on a timer or on the
  state change its own failure made.

  @id:cancel-aborts-admitted-move @unit
  Scenario: A cancel after the move admitted its node aborts the move
    Given task "t1" on the Claude account "work", whose move to the Claude account "default" admitted its node
    When the user cancels "t1"
    And Alondra looks at the changes under way
    Then the move of "t1" ends as aborted
    And no host of "t1" starts after the cancel
    And a second look at the changes under way commits nothing to the store

  @id:stored-cancelled-move-aborted @unit
  Scenario: A move an older version left under way for a cancelled task ends after a restart
    Given the state stored by version 0.3.94 holds the cancelled task "t1" with no execution, whose move to the Claude account "default" stopped after admitting its node
    When Alondra starts and looks at the changes under way
    Then the move of "t1" ends as aborted
    And no host of "t1" starts
    And a second look at the changes under way commits nothing to the store

  @id:ended-task-not-taken-over @unit
  Scenario: A takeover asked for a cancelled task does nothing
    Given the cancelled task "t1" with no execution
    When Alondra is asked to take the execution of "t1" over
    Then no owner is reserved for "t1" and no host of it starts
    And the store's revision is the same as before the request
