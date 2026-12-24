@spec:daemon-memory.context-retention
@decision:ended-tasks-live-on-disk
Feature: An ended task's saved tool outputs go a week after it ends
  Alondra saves the output of each tool a node runs, as the context a reopened or continued task
  starts from. Once a task has been done or cancelled for 7 days its saved outputs are deleted and
  their space is given back to the disk. A running task keeps all of its own.

  @id:kept-for-seven-days @unit
  Scenario: Saved outputs stay during the week after the task ends
    Given the task "Echo" was done at 10:00 on day 0 with 200 saved tool outputs
    When the retention pass runs at 09:59 on day 7
    Then "Echo" still has 200 saved tool outputs

  @id:deleted-after-seven-days @unit
  Scenario: Saved outputs go once the task has been ended for 7 days
    Given the task "Echo" was done at 10:00 on day 0 with 200 saved tool outputs
    And the running task "Foxtrot" has 50 saved tool outputs
    When the retention pass runs at 10:01 on day 7
    Then "Echo" has 0 saved tool outputs
    And "Foxtrot" still has 50 saved tool outputs

  @id:reopened-task-keeps-its-outputs @unit
  Scenario: A task reopened within the week keeps its outputs while it runs
    Given the task "Echo" was done on day 0 with 200 saved tool outputs and reopened on day 3
    When the retention pass runs on day 12 while "Echo" still runs
    Then "Echo" still has 200 saved tool outputs

  @id:week-counts-from-the-last-end @unit
  Scenario: The week counts from the last time the task ended
    Given the task "Echo" was done on day 0, reopened on day 3 and done again at 10:00 on day 5
    When the retention pass runs at 09:59 on day 12
    Then "Echo" still has its saved tool outputs

  @id:space-given-back @unit
  Scenario: The space of deleted outputs is given back to the disk
    Given a domain database holding 20 MB of saved tool outputs of tasks done 8 days ago
    When the retention pass runs and the store gives back free space
    Then the database file and its write-ahead log together are at least 18 MB smaller
