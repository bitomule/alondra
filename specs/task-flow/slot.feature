@spec:task-flow.slot
@decision:a-task-slot-is-one-state-of-the-task
Feature: A task's working slot is one state of the task, and every screen reads it
  Whose a slot is, and which tasks wait for one, is a single state of the task, changed only by the
  task's state machine. A task stores since when its slot is its own; whether it uses the slot or
  lends it is read from its situation, the one every screen reads. The admission gate takes one
  reading of that state, and the count of working tasks, the position of each task in the queue, the
  next task and the group of each task in the gate's log all come from that reading, as do the task's
  row and the header. When a task gets, lends and frees its slot is the subject of
  `task-flow.kept-slot`: the end of a host or a restart of Alondra never takes a slot away, and a host
  that ended never counts as a live one. A task that reads "waits for its turn" is in the queue, and a
  task in the queue gets a free slot. Every task in the queue shows its position, whatever else its row
  says, and the queue is listed in that order. A task the user paused has no position and is never the
  next one. A task that waits for the user lends its slot: it does not count as working and is not in
  the queue. A task whose commands run is working and says what it runs, whatever its node is doing.
  When more tasks work than the limit, the slots read as all taken and the tasks beyond the limit are
  told apart, with why they work: no text ever reads more slots taken than there are.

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

  @id:next-is-the-first-position @unit
  Scenario: The task the gate names next is the one shown in position 1
    Given the limit of working tasks is 1 and task "t-x" works
    And tasks "t-a" and "t-b" wait for a slot in that order
    And task "t-p", which waited since before both, was paused by the user
    When the gate's log and the task's detail are written from one reading of the gate
    Then the log names "t-a" as the next task and counts 2 waiting
    And "t-a" reads "1.º de 2 · 1 de 1 huecos ocupados" and "t-b" reads "2.º de 2 · 1 de 1 huecos ocupados"
    And "t-p" shows no position

  @id:every-queued-task-shows-its-position @unit
  Scenario: A delivered task that cleans up before closing shows its position in the queue
    Given the limit of working tasks is 1 and task "t-x" works
    And task "t-d", whose delivery was accepted and whose cleanup command waits for a slot, is first in the queue
    And task "t-a" is second in the queue
    When the detail of each task is shown
    Then "t-d" reads "1.º de 2" beside what it does before closing
    And "t-a" reads "2.º de 2"

  @id:queue-listed-in-its-order @unit
  Scenario: The tasks in the queue are listed in the order of their position, ahead of the other waits
    Given task "t-d", delivered and with its cleanup command waiting for a slot, is first in the queue
    And tasks "t-a" and "t-b" are second and third in the queue
    And task "t-w", which changed after all of them, waits for another task to end
    When the task list is shown
    Then "t-d", "t-a" and "t-b" are listed in that order
    And "t-w" is listed after the three

  @id:one-group-in-the-log @unit
  Scenario: The gate's log names each task in one group
    Given the limit of working tasks is 1
    And task "t-a" owns the slot and its command runs while its question card waits for the user
    And task "t-c" waits for the user's answer with nothing of its own running
    And task "t-b" waits for a slot
    When the gate writes why the queue does not move
    Then the log names "t-a" among the working tasks and nowhere else
    And the only task it names as waiting on the user is "t-c"
    And it names "t-b" as the next task

  @id:over-the-limit-reads-apart @unit
  Scenario Outline: Tasks beyond the limit are read apart from the slots taken
    Given the limit of working tasks is 5 and <what happened>, so that <working> tasks work
    And task "t-q" is first of 2 in the queue
    When the detail of "t-q" and the gate's log are written
    Then "t-q" reads "1.º de 2 · 5 de 5 huecos ocupados · <extra>"
    And the gate's log reads "5 of 5 working, <logged>"

    Examples:
      | what happened                                                           | working | extra                               | logged                             |
      | the user answered 1 task that lent its slot while 5 worked              | 6       | 1 más que volvió de tu respuesta    | 1 more back from the user's answer |
      | the user answered 2 tasks that lent their slots while 5 worked          | 7       | 2 más que volvieron de tu respuesta | 2 more back from the user's answer |
      | 1 task that lent its slot during a pause went on while 5 worked         | 6       | 1 más que volvió de una pausa       | 1 more back from a pause           |
      | the user lowered the limit from 6 to 5 while 6 worked                   | 6       | 1 más hasta que haga una pausa      | 1 more until its next pause        |
      | 1 task went on after an answer and 1 after a pause while 5 worked       | 7       | 2 más hasta que hagan una pausa     | 2 more until their next pause      |
      | Alondra restarted while 6 worked, the sixth back from the user's answer | 6       | 1 más hasta que haga una pausa      | 1 more until its next pause        |

  @id:over-the-limit-in-english @unit
  Scenario: The tasks beyond the limit are read apart in English too
    Given the limit of working tasks is 5 and the user answered 1 task that lent its slot while 5 worked
    And task "t-q" is first of 2 in the queue
    When the detail of "t-q" is shown in English
    Then "t-q" reads "1st of 2 · 5 of 5 slots taken · 1 more back from your answer"

  @id:one-state-everywhere @unit
  Scenario: Every history keeps the gate, the reasons and the screens in agreement
    Given histories generated with hosts that exit before taking their input, replaced hosts, messages to tasks that wait for the user, awaited tasks that are cancelled, commands that run while the node rests or while a card waits for the user, answers and resumed pauses with every slot taken, changes of the limit, delivered tasks that clean up before closing and restarts of Alondra
    When each step of each history is applied
    Then after every step the gate's count, the task list header's count and the tasks listed among "Trabajando" are the same
    And every task counted as working owns a slot and has a live host, a host of unknown liveness, a running command or a step Alondra owes it
    And every task that reads "espera su turno" is in the queue and owns no slot
    And no task that waits for the user with nothing of its own running is counted as working or is in the queue
    And the positions shown go from 1 to the number of tasks in the queue, each on exactly one task, and no paused task has one
    And the task the gate names next is the one shown in position 1
    And the tasks in the queue are listed in the order of their positions, ahead of every task of their group that waits for something else
    And the gate's log names no task both as working and as waiting on the user
    And no row and no line of the gate's log reads more slots taken than the limit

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
