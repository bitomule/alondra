@spec:task-flow.active-command
Feature: An active command keeps its work slot until its continuation is handled
  Repeating a query does not prove that the process has stopped. Command names and elapsed
  time are not lifecycle events and cannot release a slot or end a task.

  @id:keeps-slot @unit
  Scenario: A command left running keeps the task working
    Given a node that starts a command and ends its turn while the command remains active
    When the domain reads the task without receiving a work-ended event
    Then the task is working on its own work and holds its slot
    And the task is neither closed nor paused and no user card is created

  @id:explicit-end @unit
  Scenario: A command ending does not discard its pending continuation
    Given a node whose command remains active after its turn ends
    When the command ends and its continuation starts and ends a new turn
    Then the active work and its continuation are gone and the slot is released
    And the task remains open for its next step
