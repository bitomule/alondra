@spec:task-flow.kept-slot
@decision:a-task-keeps-its-slot-until-it-ends-or-waits-for-a-task
Feature: A task keeps its working slot until it ends or waits for another task
  A task that got a working slot owns it until it ends or waits for another task. While the task or
  Alondra does something for it (a turn, its own commands, continuous integration, a validation, the
  reading of its commit, a merge, a step Alondra takes), it uses the slot and counts as working.
  While it waits for the user with nothing of its own running, or is stopped with nobody able to move
  it (its account's usage limit,
  a pause, the Mac's memory or disk, its provider's service), it lends the slot: it does not count as
  working, another task may work meanwhile, and the slot is still its own. When what stopped it ends,
  it goes on at once, ahead of everything that waits, even if more tasks than the limit work for a
  while; how that is read on the screens is the subject of `task-flow.slot`. With more tasks working
  than the limit, a task that owns a slot beyond the limit, counting
  from the task that has owned its slot the longest, gives it back at its next pause: its turn ended
  and nothing of its own runs. Nothing that runs is cut. Whether a task uses its slot or lends it is
  read from the same situation every screen reads, so the gate and the screens count the same tasks.

  @id:alondra-works-for-it @unit
  Scenario Outline: A task Alondra does something for keeps its slot
    Given the limit of working tasks is 1
    And task "t-a" owns the slot and task "t-b" has a message waiting for its node
    When the turn of "t-a" ends and <what goes on>
    Then the gate counts 1 of 1 working and "t-b" gets no slot
    And the task list counts "t-a" among the working tasks

    Examples:
      | what goes on                                                       |
      | its command "gh run watch 42" waits for continuous integration      |
      | its validation waits for a new agent to start                      |
      | its node stopped without a reason and Alondra owes it a message     |
      | the orchestrator owes it an answer                                 |

  @id:merge-keeps-the-slot @unit
  Scenario: A delivery the user accepted keeps the slot while Alondra merges it
    Given the limit of working tasks is 1
    And task "t-a" owns a slot, delivered its pull request and waits for the user's review
    When the user accepts the delivery of "t-a"
    Then the gate counts "t-a" as working until the task ends
    And the task list counts "t-a" among the working tasks

  @id:user-wait-lends-the-slot @unit
  Scenario Outline: A task that waits for the user lends its slot
    Given the limit of working tasks is 1
    And task "t-a" owns the slot and task "t-b" has a message waiting for its node
    When the turn of "t-a" ends with <what waits for the user>
    Then "t-b" gets a slot and the gate counts 1 of 1 working
    And the task list counts "t-a" among the tasks that wait for the user
    And "t-a" still owns its slot

    Examples:
      | what waits for the user        |
      | a question to the user         |
      | a delivery the user must review |

  @id:stopped-task-lends-the-slot @unit
  Scenario Outline: A task nobody can move lends its slot
    Given the limit of working tasks is 1
    And task "t-a" owns the slot and task "t-b" has a message waiting for its node
    When "t-a" stops because of <reason>
    Then "t-b" gets a slot and the gate counts 1 of 1 working
    And "t-a" still owns its slot

    Examples:
      | reason                        |
      | its account's usage limit     |
      | a pause by the user           |
      | the Mac's memory              |
      | the disk                      |
      | its provider's service        |

  @id:answered-task-goes-on-at-once @unit
  Scenario: A task the user answers goes on at once, ahead of everything that waits
    Given the limit of working tasks is 1
    And task "t-a" lends its slot while it waits for the user's answer, and task "t-b" works
    And task "t-h" of high priority waits for a slot
    When the user answers "t-a"
    Then "t-a" takes its turn in that same decision of the gate
    And the gate counts 2 working tasks with a limit of 1 and "t-h" gets no slot

  @id:resumed-task-goes-on-at-once @unit
  Scenario: A task whose stop ended goes on at once
    Given the limit of working tasks is 1
    And task "t-a" lends its slot because the user paused it, and task "t-b" works
    When the user resumes "t-a"
    Then "t-a" goes on in the next decision of the gate and the gate counts 2 working tasks with a limit of 1

  @id:return-waits-for-memory-and-disk @unit
  Scenario: A task whose host rested needs room on the Mac to go on
    Given task "t-a" lends its slot while it waits for the user's answer, and its host rested
    And memory has no room for one more node
    When the user answers "t-a"
    Then "t-a" reads as running with the reason "memory"
    And it goes on once memory has room, without waiting for a slot

  @id:borrower-gives-the-slot-back @unit
  Scenario: The task that worked meanwhile gives the slot back at its next pause
    Given the limit of working tasks is 1
    And the gate counts 2 working tasks: "t-a", which came back from the user's answer, and "t-b", which got its slot after "t-a"
    When the turn of "t-b" ends and Alondra owes it a message
    Then "t-b" owns no slot and the gate counts 1 of 1 working
    And that message waits for its turn

  @id:borrower-is-not-cut @unit
  Scenario: Nothing the borrower runs is cut
    Given the limit of working tasks is 1
    And the gate counts 2 working tasks: "t-a", which came back from the user's answer, and "t-b", which got its slot after "t-a"
    When the turn of "t-b" ends while a command it handed Alondra runs
    Then that command keeps running and "t-b" owns its slot until the command ends

  @id:borrower-keeps-it-while-the-loan-lasts @unit
  Scenario: The borrower keeps the slot while the task that lent it still waits
    Given the limit of working tasks is 1
    And task "t-a" lends its slot while it waits for the user's answer, and task "t-b" works
    When the turn of "t-b" ends and Alondra owes it a message
    Then "t-b" takes the turn that reads it without waiting for a slot

  @id:task-wait-frees-the-slot @unit
  Scenario: A task that waits for another task frees its slot
    Given the limit of working tasks is 1
    And task "t-a" owns the slot and declared that it waits for task "t-c"
    When the turn of "t-a" ends with nothing of its own running
    Then "t-a" owns no slot and the gate counts 0 of 1 working

  @id:ended-task-wait-queues @unit
  Scenario: A task whose wait for another task ended waits for a slot
    Given the limit of working tasks is 1 and task "t-b" works
    And task "t-a" waits for task "t-c" and owns no slot
    When "t-c" ends
    Then the turn of "t-a" that reads it waits for a slot

  @id:end-frees-the-slot @unit
  Scenario Outline: A task that ends frees its slot
    Given the limit of working tasks is 1 and task "t-a" owns the slot
    When "t-a" is <end>
    Then "t-a" owns no slot and the gate counts 0 of 1 working

    Examples:
      | end       |
      | done      |
      | cancelled |

  @id:restart-keeps-the-slot @unit
  Scenario: A restart of Alondra takes no slot away
    Given the limit of working tasks is 1
    And task "t-a" owns the slot while its command runs, and task "t-b" waits for a slot
    When Alondra restarts and the command of "t-a" is reported cut
    Then the turn of "t-a" that reads it goes on with its slot
    And "t-b" still waits for a slot

  @id:stored-state-without-slots @unit
  Scenario: State stored by version 0.3.105 is read
    Given the state stored by version 0.3.105 holds task "t-a", whose turn runs, and task "t-b", which waits for the user
    When Alondra reads it
    Then the gate counts "t-a" as working
    And after the first change of the state "t-a" owns its slot and "t-b" owns none

  @id:over-the-limit-only-by-a-return @unit
  Scenario: The gate never gives a slot over the limit to a task that owns none
    Given histories generated with turns that end, questions the user answers, deliveries, merges, usage limits, pauses, waits for other tasks, restarts and changes of the limit
    When each step of each history is applied
    Then every slot the gate gives to a task that owns none is given while fewer tasks work than the limit
    And every task that ended or waits for another task with nothing of its own running owns no slot

  @id:same-count-everywhere @unit
  Scenario: The gate and every screen count the same working tasks
    Given the same generated histories
    When each step of each history is applied
    Then the tasks with an agent that the gate counts as working are the ones the header counts as working
    And no task that waits for the user with nothing of its own running is counted as working
