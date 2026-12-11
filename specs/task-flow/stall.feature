@spec:task-flow.stall
@decision:a-stopped-node-is-never-closed
Feature: A node that stops is told what it lacks, never closed
  A node whose turn ends with no result, no question and nothing it waits on through an
  Alondra tool is woken with what its task lacks, read from the task's state and never
  from what the node wrote. A validator, and the agent of a task without stages that opened
  its own round of validation, owe the results of that round while none is recorded. A turn
  that ends while the disk has no room for one more build
  pauses the node until there is room, and is not counted as a stop; a task already delivered
  that owes nothing is not paused, because it rests with nothing cut. A node that keeps
  stopping past the limit is stopped and its task waits for the user on a card that says
  what it lacks: nothing is cancelled, closed or delivered for it, and no new agent takes
  the task until the user chooses. How the close of a stall case is refused, and what
  happens past the limit of stops, is in task-flow.cancel.

  @id:wake-names-unpresented-pr
  Scenario: A node that registered its pull request and stopped without presenting it
    Given task "t-a" whose node registered its pull request "example/repo#7" and has not presented it
    When the turn of its node ends with no result, no question and nothing it waits on
    Then Alondra wakes the node with the line "Your pull request example/repo#7 is open and not presented: present it with present_result, or ask the user with ask."
    And no stall case is opened

  @id:wake-names-missing-validation
  Scenario: A validator that stopped before recording its results
    Given staged task "t-a" whose validator has recorded no validation of round 1
    When the turn of its validator ends with no result, no question and nothing it waits on
    Then Alondra wakes the validator with the line "You validate round 1 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."

  @id:wake-names-own-missing-validation
  Scenario: The agent of a task without stages that opened its own round and stopped before recording it
    Given task without stages "t-a" whose agent called "ready_for_validation", which opened round 1, and has recorded no result of it
    When the turn of its agent ends with no result, no question and nothing it waits on
    Then Alondra wakes the agent with the line "You validate round 1 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."
    And no stall case is opened

  @id:wake-ignores-what-the-node-wrote
  Scenario: The wake depends on the task's state alone
    Given two tasks "t-a" and "t-b" in the same state whose nodes ended their turns with different last messages
    When Alondra wakes both nodes
    Then both wakes hold the same lines but for the task's id and title

  @id:no-room-on-disk-pauses
  Scenario: A turn that ends while the disk has no room for one more build pauses the node
    Given staged task "t-a" whose validator ends a turn with no result, no question and nothing it waits on
    And the disk has less room than one more build needs
    When Alondra handles the end of that turn
    Then the validator is paused for the disk
    And the turn is not counted as a stop and no stall case is opened
    And no new validator starts for "t-a"

  @id:room-on-disk-resumes
  Scenario: The node the disk paused resumes when there is room
    Given staged task "t-a" whose validator Alondra paused for the disk at the end of a turn
    When the disk has room for one more build again
    Then the same validator resumes with a message that says the disk had no room and it can now run again what was cut
    And "t-a" has as many executions as before the pause

  @id:delivered-node-owing-nothing-is-not-paused
  Scenario: A node that already delivered and owes nothing is not paused for the disk
    Given task "t-a" whose delivery waits for the user and whose node has nothing left to do
    And the disk has less room than one more build needs
    When the turn of that node ends with no result, no question and nothing it waits on
    Then the node is not paused for the disk
    And when the disk has room for one more build again the node is not told so

  @id:delivery-owing-work-is-paused
  Scenario: A delivery the user sent back is paused for the disk like a task in progress
    Given task "t-a" whose delivery the user sent back with changes to make
    And the disk has less room than one more build needs
    When the turn of its node ends with no result, no question and nothing it waits on
    Then the node is paused for the disk
    And the turn is not counted as a stop and no stall case is opened

  @id:orchestrator-instructs
  Scenario: The orchestrator tells the stopped node what to do
    Given task "t-a" whose node stopped, with its stall case "stalled-t-a-1" open
    When the orchestrator settles "stalled-t-a-1" with the instruction "Run the suites of the rules crate only"
    Then the node of "t-a" gets a turn with "Run the suites of the rules crate only"
    And "stalled-t-a-1" is answered

  @id:user-goes-on
  Scenario: The user lets the task go on
    Given staged task "t-a" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "go-on" with the note "Free space in the build cache first"
    Then the stage the task was in starts again with "Free space in the build cache first"
    And the count of stops of "t-a" starts again

  @id:user-reviews-as-is
  Scenario: The user reviews the pull request as it is
    Given staged task "t-a" with its open pull request "example/repo#7" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "review-as-is"
    Then the delivery card of "example/repo#7" reaches the user and says it was not validated
    And no validator starts for "t-a"

  @id:user-cancels
  Scenario: The user cancels from that card
    Given staged task "t-a" titled "Fix refunds" with its open pull request "example/repo#7" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "cancel"
    Then "t-a" is cancelled
    And Alondra closes "example/repo#7" on GitHub with the comment "Cancelled in Alondra: Fix refunds"

  @id:stored-close-option
  Scenario: A stall case stored by version 0.3.72 with the option to close
    Given the state stored by version 0.3.72 holds the open stall case "stalled-t-a-1" of task "t-a" with the options to instruct and to close
    When Alondra reads that state and the orchestrator settles "stalled-t-a-1" with close
    Then it is refused with "stall_never_closes"
    And "t-a" is not cancelled
