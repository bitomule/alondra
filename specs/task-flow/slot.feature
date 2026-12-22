@spec:task-flow.slot
@decision:a-task-slot-is-one-state-of-the-task
Feature: A task's working slot is one state of the task, and every screen reads it
  Whose a slot is, and which tasks wait for one, is a single state of the task, changed only by the
  task's state machine. A task stores since when its slot is its own; whether it uses the slot or
  lends it is read from its situation, the one every screen reads. The admission gate, the reason a
  task shows and every screen read that and nothing else, so they can never disagree. When a task
  gets, lends and frees its slot is the subject of `task-flow.kept-slot`: the end of a host or a
  restart of Alondra never takes a slot away, and a host that ended never counts as a live one. A
  task that reads "waits for its turn" is in the queue, and a task in the queue gets a free slot. A
  task that waits for the user lends its slot: it does not count as working and is not in the queue.
  A task whose commands run is working and says what it runs, whatever its node is doing.

  @id:turn-means-queued @unit
  Scenario: A task that reads "waits for its turn" is in the queue and gets a free slot
    Given the limit of working tasks is 3 and 1 task works
    And task "t-a" whose host was released after its turn ended with a continuation still owed
    When the admission gate decides
    Then "t-a" gets a slot and its node takes its turn
    And while a slot is free every task that reads "espera su turno" gets one in the same decision

  @id:lapsed-task-wait-queues @unit
  Scenario: A task whose awaited task is cancelled is queued without any message from the user
    Given the limit of working tasks is 3 and 1 task works
    And task "t-a" that waits for task "t-b"
    When "t-b" is cancelled
    Then "t-a" is queued with the cancellation of "t-b" as its input
    And "t-a" gets a slot and its node takes its turn with that input

  @id:host-ends-before-its-turn @unit
  Scenario: A host that ends before taking its turn is recorded dead in the same step and its task goes on in its slot
    Given the limit of working tasks is 1 and task "t-a" was granted the slot for its turn
    And task "t-b" waits for a slot
    When the host of "t-a" exits with code 0 before it took its input
    Then in that same step "t-a" has no live host and the input is still owed to "t-a"
    And "t-a" still owns its slot and its next host takes that input without waiting for its turn
    And the gate counts 1 of 1 working and "t-b" gets no slot

  @id:old-host-exit-frees-nothing @unit
  Scenario: The exit of a replaced host does not free the slot of the host that replaced it
    Given task "t-a" whose host 2 holds its slot after host 1 was replaced
    When the exit of host 1 is observed
    Then "t-a" holds its slot through host 2
    And the gate counts "t-a" as 1 working task

  @id:user-wait-is-not-queued @unit
  Scenario: A message recorded for a task that waits for the user neither queues it nor counts it as working
    Given the limit of working tasks is 3
    And task "t-a" that owns a slot, waits for the user's answer to its question card and has no live host
    When the user's earlier message for "t-a" is recorded and the admission gate counts
    Then the gate counts 0 working tasks and "t-a" is not in the queue
    And "t-a" still owns its slot
    And the task list header counts "t-a" once, among the tasks waiting for the user

  @id:commands-are-working @unit
  Scenario: A task whose command runs while its node rests is shown working with what it runs
    Given the limit of working tasks is 3
    And task "t-a" whose node rests with nothing in its host
    And its command "sh .scratch/all2.sh", handed to Alondra with run_command, runs
    When the task list, the task's detail and "alondra status" show "t-a"
    Then each shows "t-a" among "Trabajando" with "ejecutando sh .scratch/all2.sh"
    And the gate counts "t-a" as 1 working task, the same count the task list header shows

  @id:commands-while-waiting-for-a-task @unit
  Scenario: A task that waits for another task while its command runs is working until the command ends
    Given task "t-a" that waits for task "t-b" while its command "bazelisk test //crates/core:core_test" runs
    When the task list shows "t-a"
    Then it shows "t-a" among "Trabajando" with "ejecutando bazelisk test //crates/core:core_test"
    And after the command ends and the turn that reads its outcome ends, "t-a" reads that it waits for "t-b" and holds no slot

  @id:one-state-everywhere @unit
  Scenario: Every history keeps the gate, the reasons and the screens in agreement
    Given histories generated with hosts that exit before taking their input, replaced hosts, messages to tasks that wait for the user, awaited tasks that are cancelled, commands that run while the node rests and restarts of Alondra
    When each step of each history is applied
    Then after every step the gate's count, the task list header's count and the tasks listed among "Trabajando" are the same
    And every task counted as working owns a slot and has a live host, a host of unknown liveness, a running command or a step Alondra owes it
    And every task that reads "espera su turno" is in the queue and owns no slot
    And no task that waits for the user is counted as working or is in the queue

  @id:restart-reconciles @unit
  Scenario: A start of Alondra records in one step the hosts that are gone and takes no slot away
    Given Alondra stopped while tasks "t-a" and "t-b" owned slots and a turn of each ran
    And when it starts again only the host process of "t-a" is alive
    When Alondra starts
    Then in one step the host of "t-b" is recorded dead and the turn it left is owed to "t-b"
    And "t-a" and "t-b" still own their slots
    And the next host of "t-b" takes that turn without waiting for its turn in the queue

  @id:stored-grants-read @unit
  Scenario: The admission state written by version 0.3.102 is read into the task's slot state
    Given the admission file written by version 0.3.102 grants a slot to task "t-a", which has no live host, no running command and waits for the user
    And that file lists task "t-b" as waiting for its turn since 15:43:02
    When Alondra reads it
    Then "t-a" owns no slot, because a grant in that file gives none
    And "t-b" is queued with 15:43:02 as the time it started waiting
