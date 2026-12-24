@spec:spec-writes.writes
Feature: Alondra writes approved specs between the agent's turns
  The spec files the user approved reach the task's worktree only while no agent of the task
  works: no turn runs and no message was handed to its agent. A message Alondra queued for the
  agent as its turn ended, such as the reminder that the turn ended with nothing delivered, waits
  until the files are written, so the agent's next turn starts with them in the worktree and with
  the message that tells it to commit them. If the task's folder was released while the user
  decided, Alondra makes it again first. If writing them fails, the agent gets its messages
  anyway: a task never stays stopped waiting for Alondra.

  @id:no-write-during-a-turn @unit
  Scenario: Nothing is written while the agent's turn runs
    Given a task without stages whose agent presented a plan with the spec "specs/billing/partial.feature"
    When the user approves the plan while the agent's turn runs
    And Alondra looks for approved specs to write
    Then "specs/billing/partial.feature" is not in the worktree

  @id:written-before-the-reminder @unit
  Scenario: The files are written before a message queued at the turn's end reaches the agent
    Given a task without stages whose plan with the spec "specs/billing/partial.feature" the user approved during its agent's turn
    When that turn ended with nothing delivered, so Alondra queued the reminder that it ended empty
    Then the reminder does not reach the agent while "specs/billing/partial.feature" is not written

  @id:written-before-the-reminder-2 @unit
  Scenario: The files are written before a message queued at the turn's end reaches the agent (2)
    Given a task without stages whose plan with the spec "specs/billing/partial.feature" the user approved during its agent's turn
    And that turn ended with nothing delivered, so Alondra queued the reminder that it ended empty
    And the reminder does not reach the agent while "specs/billing/partial.feature" is not written
    When Alondra looks for approved specs to write
    Then "specs/billing/partial.feature" is in the worktree
    And the agent's next turn gets the reminder and the message to commit "specs/billing/partial.feature" exactly as it is

  @id:released-folder-comes-back-first @unit
  Scenario: A change approved after the task's folder was released is written and wakes the agent
    Given a task without stages whose agent rests while the user decides a change of its specs with "specs/billing/partial.feature"
    And Alondra released the task's worktree folder while it waited
    When the user approves the change and Alondra looks for approved specs to write
    Then the folder exists again at the same path on the branch it was on, with "specs/billing/partial.feature" in it
    And the agent gets a turn with the message to commit "specs/billing/partial.feature" exactly as it is

  @id:failed-write-lets-messages-through @unit
  Scenario: A failed write lets the messages through
    Given a task without stages whose approved spec "specs/billing/partial.feature" Alondra owes its worktree
    And its agent rests with the reminder that its turn ended empty queued
    When writing "specs/billing/partial.feature" fails with "No space left on device"
    Then the daemon's log says the approved specs of the task could not be written, with "No space left on device"
    And the reminder reaches the agent
