@spec:task-screens.waiting-group
Feature: One group for every task that waits
  A task that waits, whether for room to start (a free slot, memory, disk, usage, the provider's
  service) or for something else (another task, a plan review, a step, a delivery the user has not
  accepted), is in one group of the task list, «En espera». The list has no group «En cola», and
  the header counts every waiting task once under the same word. Each row still says what it waits
  for, so waiting for room and waiting for something else stay told apart on the row.

  @id:one-group @unit
  Scenario: Tasks that wait for room and tasks that wait for something else share one group
    Given a task waits for a free slot
    And a task waits for memory
    And a task waits for another task to end
    And a task was delivered and waits for the user
    When the task list is shown in Spanish
    Then it has one group "En espera" that holds the four tasks
    And its groups are exactly "En espera"

  @id:group-title-per-language @unit
  Scenario Outline: The group has one name in each language
    Given a task waits for a free slot
    When the task list is shown in <language>
    Then its only group is "<group>"

    Examples:
      | language | group      |
      | Spanish  | En espera  |
      | English  | Waiting    |

  @id:row-says-what-it-waits-for @unit
  Scenario: A row that waits for room says what it waits for
    Given a task waits for disk space
    When the task list is shown in Spanish
    Then its row in "En espera" reads "Espacio en disco · se reanuda sola"

  @id:held-starts-said-on-the-group @unit
  Scenario: The group says why new starts are held
    Given the Mac is short of memory and new starts are held
    And a task waits for memory
    When the task list is shown in Spanish
    Then the group "En espera" has the subtitle "Los arranques nuevos esperan: el Mac va justo de memoria"

  @id:resumed-task-that-waits-for-room @unit
  Scenario: A task you resumed that waits for room is in the waiting group
    Given a task you paused was resumed and waits for a free slot
    When the task list is shown in Spanish
    Then the task is in the group "En espera"

  @id:header-counts-once @unit
  Scenario: The header counts every waiting task once
    Given 7 tasks wait for room to start
    And 23 tasks wait for something else
    When the header is shown in Spanish
    Then it has the count "30 en espera"
    And no count of the header is labelled "en cola"
