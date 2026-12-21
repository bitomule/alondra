@spec:task-flow.declared-wait
@decision:a-running-task-always-says-what-it-waits-for
Feature: A running task always says what it is doing or what it waits for
  A task in progress reads as running only together with one reason from a closed list: its node
  works, its own commands run, or the task waits for room on the disk, for free memory, for its
  turn, for its account's usage limit, for the provider's API, for other tasks, for a step of
  Alondra, or it is paused by the user. A task whose host rested reads the same reason it rested
  for, so a running task with no host and no reason cannot be built. The reason is stored with the
  task and every screen and the command line show it. State stored by an earlier version, with no
  reason, reads with the reason its lifecycle gives. A task whose commands run is working: every
  screen shows it as working, with the commands it runs, and never as waiting. Waiting is only for
  what does not move: its turn, the disk or memory Alondra holds it for, other tasks, the usage
  limit, the provider's API, a step of Alondra, or the user.

  @id:rests-on-its-commands @unit
  Scenario: A task whose host rested while its commands run is working
    Given task "t-a" whose node handed Alondra the command "bazelisk test //crates/core:core_test" with run_command at 10:42 and ended its turn
    When the host of "t-a" rests with nothing in it
    Then "t-a" reads as running with the reason "commands"
    And the TUI, the iOS app and the Mac app show "t-a" as working, in the working section of the task list
    And the task list line of "t-a" says "Running · running `bazelisk test //crates/core:core_test` · since 10:42"
    And in Spanish it says "En marcha · ejecutando `bazelisk test //crates/core:core_test` · desde las 10:42"

  @id:runs-several-commands @unit
  Scenario: A task whose host rested while several of its commands run is working
    Given task "t-a" whose node handed Alondra the commands "bazelisk build //crates/core" and "bazelisk test //crates/core:core_test" with run_command at 10:42 and ended its turn
    When the host of "t-a" rests with nothing in it
    Then "t-a" reads as running with the reason "commands"
    And the TUI, the iOS app and the Mac app show "t-a" as working, in the working section of the task list
    And the task list line of "t-a" says "Running · running 2 commands · `bazelisk build //crates/core` · since 10:42"

  @id:rests-on-usage-limit @unit
  Scenario: A task whose host rested on its account's usage limit
    Given task "t-a" whose turn ended on its account's usage limit
    When the host of "t-a" rests with nothing in it
    Then "t-a" reads as running with the reason "usage"
    And the task list line of "t-a" says "Running · waits for its account's usage limit"

  @id:rests-on-other-tasks @unit
  Scenario: A task whose host rested while it waits for another task
    Given task "t-a" whose node declared with wait_for_tasks that it waits for task "t-b" titled "Fix refunds"
    When the host of "t-a" rests with nothing in it
    Then "t-a" reads as running with the reason "tasks"
    And the task list line of "t-a" says "Running · waits for «Fix refunds»"

  @id:held-for-the-disk @unit
  Scenario: A task whose next turn the disk holds
    Given task "t-a" whose next turn the admission gate holds because the disk is under its floor
    When the host of "t-a" rests with nothing in it
    Then "t-a" reads as running with the reason "disk"
    And the task list line of "t-a" says "Running · waits for room on the disk"

  @id:held-for-memory @unit
  Scenario: A task whose next turn memory holds
    Given task "t-a" with a message waiting for it
    And memory has no room for one more node
    When the admission gate holds the turn of "t-a"
    Then "t-a" reads as running with the reason "memory"
    And the task list line of "t-a" says "Running · waits for free memory"

  @id:waits-for-its-turn @unit
  Scenario: A task that waits for a free slot
    Given 3 of 3 slots are working and task "t-a" has a message waiting for it
    When the admission gate puts "t-a" in its queue
    Then "t-a" reads as running with the reason "turn"
    And the task list line of "t-a" says "Running · waits for its turn"

  @id:paused-by-the-user @unit
  Scenario: A task the user paused
    Given running task "t-a" whose node works
    When the user pauses "t-a"
    Then "t-a" reads as running with the reason "paused"
    And the task list line of "t-a" says "Running · paused by you"

  @id:working @unit
  Scenario: A task whose node is in a turn
    Given task "t-a" whose host was handed a message
    When its node's turn starts
    Then "t-a" reads as running with the reason "working"
    And the task list line of "t-a" says "Running · working"

  @id:never-running-without-a-reason @unit
  Scenario: No history leaves a running task with no host and no reason
    Given the machine model generates histories of tasks that start, work, hand commands, wait for other tasks, hit the usage limit, are held for the disk or memory, rest, are told messages, restart and are retaken
    When each history runs step by step
    Then after every step each running task has either a host whose node works or exactly one reason from the closed list
    And no step leaves a running task whose reason is missing

  @id:stored-before-reasons @unit
  Scenario: A running task stored by version 0.3.93 with its host released
    Given the state stored by version 0.3.93 holds running task "t-a" whose host was released while one of its commands ran
    When Alondra reads that state
    Then "t-a" reads as running with the reason "commands"

  @id:reason-reaches-every-screen @unit
  Scenario: Every client reads the same reason
    Given task "t-a" running with the reason "disk"
    When the command line, the TUI, the iOS app and the Mac app read the task list
    Then each of them gets the reason "disk" for "t-a" from the same read index row
