@spec:running-reason.held-input
@decision:a-running-task-always-says-what-it-waits-for
Feature: A message for a waiting task reaches it, and no host starts before its turn
  A message told to a task that waits is kept and handed to its node exactly once, as the first
  thing its next turn reads. A task whose turn the admission gate holds for the disk, memory or a
  slot gets no host while it is held: the host starts only once the gate gives the task its turn,
  and it is never closed while it holds a message it has not handed. The command line answers a
  message for a waiting task by naming the wait, and asks the user to act only when the user
  paused the task.

  @id:no-host-while-held @unit
  Scenario: No host starts while the gate holds the turn
    Given task "t-a" resting with no host, and memory has no room for one more node
    When the user tells "t-a" the message "Run the suites again"
    Then no host starts for "t-a"
    And "t-a" reads as running with the reason "memory"
    And the message "Run the suites again" stays pending for "t-a"

  @id:held-message-handed-on-turn @unit
  Scenario: The kept message is handed once the turn comes
    Given task "t-a" resting with no host, with the message "Run the suites again" pending and its turn held for memory
    When memory has room for one more node and the admission gate gives "t-a" its turn
    Then one host starts for "t-a"
    And that host is handed "Run the suites again" exactly once, before any other input
    And "t-a" reads as running with the reason "working"

  @id:unhanded-input-keeps-the-host @unit
  Scenario: A host holding a message it has not handed is not closed
    Given task "t-a" whose host started for its turn and has not yet handed the pending message "Run the suites again"
    When the host of "t-a" stays without a turn for longer than the idle release waits
    Then the host of "t-a" is not closed
    And the message "Run the suites again" is still pending for "t-a"

  @id:message-during-release @unit
  Scenario: A message that arrives while the host is being closed
    Given task "t-a" whose host is closing because it rests with nothing in it
    When the user tells "t-a" the message "Run the suites again" before the close is recorded
    Then the close ends and "t-a" reads as running with the reason "turn"
    And the next host of "t-a" is handed "Run the suites again" exactly once

  @id:send-names-the-disk @unit
  Scenario: The command line names a wait for the disk
    Given task "t-a" running with the reason "disk"
    When the user runs alondra send for "t-a" with the message "Run the suites again" in English
    Then the command answers "Message kept: the task waits for room on the disk and gets it as soon as there is room; you need not do anything"

  @id:send-names-memory @unit
  Scenario: The command line names a wait for memory, in Spanish
    Given task "t-a" running with the reason "memory"
    When the user runs alondra send for "t-a" with the message "Vuelve a pasar los tests" in Spanish
    Then the command answers "Mensaje guardado: la tarea espera memoria libre y lo recibe en cuanto la haya; no tienes que hacer nada"

  @id:send-names-usage @unit
  Scenario: The command line names a wait for the usage limit
    Given task "t-a" running with the reason "usage"
    When the user runs alondra send for "t-a" with the message "Run the suites again" in English
    Then the command answers "Message kept: the task waits for its account's usage limit and gets it when the limit renews; you need not do anything"

  @id:send-asks-only-when-paused-by-user @unit
  Scenario: The command line asks to resume only a task the user paused
    Given task "t-a" running with the reason "paused"
    When the user runs alondra send for "t-a" with the message "Run the suites again" in English
    Then the command answers "Message kept: the node gets it when you resume it"
