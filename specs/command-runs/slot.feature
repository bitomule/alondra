@spec:command-runs.slot
@decision:a-task-holds-its-slot-while-its-commands-run
Feature: A task whose commands run holds its working slot
  The limit of simultaneous work counts tasks, not agents. A task takes one slot while it works:
  while its node runs a turn, while one or more of its own commands handed to Alondra with
  run_command run, or both at once. It takes one slot however many of those it has. The slot passes
  from the node's turn to its commands and back to the turn that reads their outcome without going
  through the queue again, so a task never waits for its own work and never counts twice. A command
  of a task that holds no slot waits for its turn in the same queue as any other turn, with the
  state every queued task already has ("Queued · waits for its turn"), and starts when the task gets a slot.
  With the same priority, the waiting work of a task already started goes before the start of a new
  task. Nothing running is cut when the slots are full or the limit is lowered.

  @id:command-holds-the-slot @unit
  Scenario: A task whose node ended its turn on a command keeps its slot
    Given the limit of working tasks is 2
    And task "t-a" whose node handed Alondra the command "bazelisk test //crates/core:core_test" with run_command and ended its turn
    When the admission gate counts the working tasks
    Then "t-a" takes 1 of the 2 slots while its command runs
    And the task list header says "1 of 2 working", the same count the gate uses

  @id:several-commands-one-slot @unit
  Scenario: A task with a turn and several commands running takes one slot
    Given the limit of working tasks is 3
    And task "t-a" with 4 of its commands running and its node in a turn
    When the admission gate counts the working tasks
    Then "t-a" takes exactly 1 of the 3 slots

  @id:more-commands-than-slots @unit
  Scenario: With more tasks running commands than slots, the extra task waits for its turn
    Given the limit of working tasks is 2
    And tasks "t-a" and "t-b" whose nodes each handed Alondra one command with run_command and ended their turns
    And task "t-c" with a message waiting for its node
    When the admission gate decides on "t-c"
    Then "t-c" gets no slot while the commands of "t-a" and "t-b" run
    And the task list line of "t-c" says "Queued · waits for its turn"

  @id:more-commands-than-slots-2 @unit
  Scenario: With more tasks running commands than slots, the extra task waits for its turn (2)
    Given the limit of working tasks is 2
    And tasks "t-a" and "t-b" whose nodes each handed Alondra one command with run_command and ended their turns
    And task "t-c" with a message waiting for its node
    And the admission gate decides on "t-c"
    And "t-c" gets no slot while the commands of "t-a" and "t-b" run
    And the task list line of "t-c" says "Queued · waits for its turn"
    When the command of "t-a" ends and the node of "t-a" ends the turn that reads its outcome with nothing running
    Then "t-c" gets the slot of "t-a" and its node takes its turn

  @id:outcome-turn-keeps-the-slot @unit
  Scenario: The turn that reads a command's outcome does not queue again
    Given the limit of working tasks is 2
    And tasks "t-a" and "t-b" each running one command, and task "t-c" waiting for its turn
    When the command of "t-a" ends
    Then the node of "t-a" is woken with the outcome at once, before "t-c"
    And "t-c" still waits for its turn
    And the gate counts 2 working tasks during the whole handover

  @id:command-waits-for-a-slot @unit
  Scenario: A command of a task that holds no slot waits for its turn
    Given the limit of working tasks is 2 and tasks "t-a" and "t-b" hold both slots
    And task "t-c" holds no slot
    When a run_command call of "t-c" with the command "bazelisk build //crates/core" is accepted
    Then that command does not start
    And the task list line of "t-c" says "Queued · waits for its turn"

  @id:command-waits-for-a-slot-2 @unit
  Scenario: A command of a task that holds no slot waits for its turn (2)
    Given the limit of working tasks is 2 and tasks "t-a" and "t-b" hold both slots
    And task "t-c" holds no slot
    And a run_command call of "t-c" with the command "bazelisk build //crates/core" is accepted
    And that command does not start
    And the task list line of "t-c" says "Queued · waits for its turn"
    When "t-a" ends its work with nothing running
    Then the command of "t-c" starts and "t-c" takes the freed slot

  @id:started-work-goes-first @unit
  Scenario Outline: The queue orders the work of started tasks before new starts of the same priority
    Given the limit of working tasks is 1 and the slot is taken
    And the queue holds <first> and <second>, the second waiting since earlier
    When the slot is freed
    Then <winner> gets it

    Examples:
      | first                                        | second                                        | winner                                        |
      | a waiting command of started task "t-a"      | the start of new task "t-n" of the same priority | a waiting command of started task "t-a"      |
      | the start of new high priority task "t-h"    | a waiting command of normal priority task "t-a" | the start of new high priority task "t-h"    |

  @id:paused-node-command-holds-the-slot @unit
  Scenario: A command that runs while its node is paused still holds the slot
    Given the limit of working tasks is 2
    And task "t-a" whose command runs while its node is paused for the Mac's memory
    When the admission gate counts the working tasks
    Then "t-a" takes 1 of the 2 slots until its command ends

  @id:lower-limit-cuts-nothing @unit
  Scenario: Lowering the limit cuts no running command
    Given the limit of working tasks is 3 and tasks "t-a", "t-b" and "t-c" each run one command
    When the user sets the limit to 2
    Then the three commands keep running
    And no new work gets a slot until fewer than 2 tasks work

  @id:restart-frees-the-slot @unit
  Scenario: After Alondra restarts, the cut commands' turn passes the gate like any other
    Given the limit of working tasks is 1 and task "t-a" running one command, and task "t-b" waiting for its turn
    When Alondra restarts and the command of "t-a" is reported cut
    Then the turn of "t-a" that reads that it was cut waits in the queue like any other turn
    And the gate counts the slot of "t-a" free until that turn is granted

  @id:stored-running-command-counts @unit
  Scenario: A command recorded by version 0.3.99 counts once read
    Given the state stored by version 0.3.99 holds task "t-a" with one command started and not ended
    When Alondra reads that state
    Then "t-a" takes one slot until its command ends
