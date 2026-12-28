@spec:disk-gate.room-wakes
@decision:running-reason/a-running-task-always-says-what-it-waits-for
Feature: Room on the disk wakes the tasks that wait for it
  A task whose turn the disk held and whose host rested waits with the reason "disk", with nothing
  pending. The reading of the disk that finds room again above its floor and
  margin is the event that ends that wait: the gate gives those tasks their turn in the order they
  waited, and each gets a host. A task that rested with nothing pending is handed the line that says
  the disk had no room and it can run again what was cut. No clock decides it, and a restart in
  between keeps the wait.

  @id:resting-task-wakes-on-room @unit
  Scenario: A task resting with nothing pending wakes when the disk has room
    Given task "t-a" whose next turn the disk held, whose host rested, and that has no message pending
    When a reading of the disk finds room for one more build above its floor and margin
    Then the admission gate gives "t-a" its turn without any clock advancing
    And one host starts for "t-a" and is handed the line "The disk had no room for one more build; there is room again: run again what was cut."
    And "t-a" reads as running with the reason "working"

  @id:no-room-no-host @unit
  Scenario: While the readings find no room nothing starts
    Given task "t-a" whose next turn the disk held and whose host rested
    When 5 readings in a row find the disk under its floor
    Then no host starts for "t-a"
    And "t-a" reads as running with the reason "disk"

  @id:room-for-one-of-two @unit
  Scenario: Room for one build wakes the task that waited longest
    Given tasks "t-a" and "t-b" whose turns the disk held, "t-a" first
    When a reading finds room for exactly one more build
    Then "t-a" gets its turn and reads as running with the reason "working"
    And "t-b" reads as running with the reason "disk"

  @id:restart-keeps-the-disk-wait @unit
  Scenario: A restart keeps the wait for the disk
    Given task "t-a" whose next turn the disk held and whose host rested
    When Alondra restarts and its first reading finds the disk under its floor
    Then "t-a" reads as running with the reason "disk" and no host starts for it
    And when a later reading finds room "t-a" gets its turn

  @id:pending-message-replaces-the-line @unit
  Scenario: A task with a message pending is handed that message and no extra line when the disk has room
    Given task "t-a" whose next turn the disk held and whose host rested
    And a message waits for "t-a"
    When a reading finds room again
    Then "t-a" gets a host that is handed the message
    And the line that says the disk had no room is not handed
