@spec:task-screens.active-command
Feature: A long-running query remains working with its command and original start time
  A node may repeatedly check whether external work has finished. The screen does not infer a
  new state from its command or from how long it has run.

  @id:ten-hours @unit
  Scenario Outline: An active query is still working after ten hours
    Given a working task with a command that began at 00:00
    When the task is shown at 00:00 and again at 10:00 with the same active command
    Then its state is "<state>" and its current activity says it began at 00:00
    And its background row retains the command and its original timestamp
    And the task remains open and holds its work slot

    Examples:
      | language | state      |
      | English  | Working    |
      | Spanish  | Trabajando |

  @id:ended-command @unit
  Scenario: A command that ended is no longer presented as running
    Given a command that began at 00:00 and ended at 10:00
    When the task detail is shown
    Then its background row shows that it finished and its duration
    And the current activity no longer names that command as running
