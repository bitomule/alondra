@spec:node-stall.stall
@decision:host-state/a-stopped-node-is-never-closed
Feature: A node that stops is told what it lacks, never closed
  A node whose turn ends with no result, no question and nothing it waits on through an
  Alondra tool is woken with what its task lacks, read from the task's state and never
  from what the node wrote. A validator, and the agent of a task without stages that opened
  its own round of validation, owe the results of that round while none is recorded. A disk
  short of room for one more build does not explain a stop:
  Alondra never assumes that a node waits for the disk. It wakes the node at once like any
  other, counts the stop, and adds that the disk is short and how to say so if that is what
  stopped it. Only a node that says it with wait_for_machine waits for the disk. A task
  already delivered that owes nothing is neither woken nor told about the disk. A node that
  keeps stopping past the limit is stopped and its task waits for the user on a card that says
  what it lacks: nothing is cancelled, closed or delivered for it, and no new agent takes
  the task until the user chooses. How the close of a stall case is refused, and what
  happens past the limit of stops, is in task-flow.cancel.

  @id:wake-names-unpresented-pr @unit
  Scenario: A node that registered its pull request and stopped without presenting it
    Given task "t-a" whose node registered its pull request "example/repo#7" and has not presented it
    When the turn of its node ends with no result, no question and nothing it waits on
    Then Alondra wakes the node with the line "Your pull request example/repo#7 is open and not presented: present it with present_result, or ask the user with ask."
    And no stall case is opened

  @id:wake-names-missing-validation @unit
  Scenario: A validator that stopped before recording its results
    Given staged task "t-a" whose validator has recorded no validation of round 1
    When the turn of its validator ends with no result, no question and nothing it waits on
    Then Alondra wakes the validator with the line "You validate round 1 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."

  @id:wake-names-plan-sent-back @unit
  Scenario: A node whose plan the user sent back stopped without presenting it again
    Given task "t-a" whose latest plan the user sent back with changes and whose node has registered no pull request
    When the turn of its node ends with no new plan, no question and nothing it waits on
    Then Alondra wakes the node with the line "The user sent your plan back with changes and has no new one in front of them: present it again through plan mode, or ask for what you need with ask."
    And no stall case is opened

  @id:wake-names-own-missing-validation @unit
  Scenario: The agent of a task without stages that opened its own round and stopped before recording it
    Given task without stages "t-a" whose agent called "ready_for_validation", which opened round 1, and has recorded no result of it
    When the turn of its agent ends with no result, no question and nothing it waits on
    Then Alondra wakes the agent with the line "You validate round 1 of task t-a and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."
    And no stall case is opened

  @id:wake-ignores-what-the-node-wrote @unit
  Scenario: The wake depends on the task's state alone
    Given two tasks "t-a" and "t-b" in the same state whose nodes ended their turns with different last messages
    When Alondra wakes both nodes
    Then both wakes hold the same lines but for the task's id and title

  @id:short-disk-wakes-at-once @unit
  Scenario: A turn that ends while the disk is short wakes the node at once
    Given staged task "t-a" whose validator ends a turn with no result, no question and nothing it waits on
    And the disk has less room than one more build needs
    When Alondra handles the end of that turn
    Then Alondra wakes the validator with what its task lacks, while the disk is still short
    And the wake holds the line "The disk has less room than one more build needs. If that stopped you, call wait_for_machine with resource disk and end your turn. If you wait for the user, send them a card: they do not read what you write here."
    And the turn is counted as a stop
    And "t-a" does not read as waiting for the disk

  @id:short-disk-reaches-the-orchestrator @unit
  Scenario: A node that keeps stopping while the disk is short reaches the orchestrator
    Given task "t-a" whose node Alondra woke 3 times in a row while the disk had less room than one more build needs
    When its next turn ends with no result, no question and nothing it waits on
    Then a stall case of "t-a" is opened for the orchestrator, while the disk is still short

  @id:room-leaves-out-the-disk-line @unit
  Scenario: With room on the disk the wake does not mention it
    Given task "t-a" whose node ends a turn with no result, no question and nothing it waits on
    And the disk has room for one more build
    When Alondra wakes the node
    Then the wake holds no line that starts with "The disk has less room"

  @id:node-says-the-disk-stopped-it @unit
  Scenario: A node that says the disk stopped it waits for the disk
    Given task "t-a" whose node called wait_for_machine with resource "disk" and ended its turn
    And the disk has less room than one more build needs
    When the admission gate looks at the queue
    Then "t-a" reads as running with the reason "disk"
    And the turn is not counted as a stop and no stall case is opened
    And when the disk has room for one more build again the same node resumes, with as many executions as before

  @id:stored-assumed-disk-wait @unit
  Scenario: A node that version 0.3.104 left waiting for the disk by assumption is woken
    Given the state stored by version 0.3.104 holds task "t-a" whose turn ended with no result, no question and nothing its node waited on, recorded as waiting for the machine because the disk was short
    And the disk still has less room than one more build needs
    When Alondra reads that state and applies its next command
    Then the node of "t-a" is woken once with what its task lacks

  @id:delivered-node-owing-nothing-is-not-paused @unit
  Scenario: A node that already delivered and owes nothing is not paused for the disk
    Given task "t-a" whose delivery waits for the user and whose node has nothing left to do
    And the disk has less room than one more build needs
    When the turn of that node ends with no result, no question and nothing it waits on
    Then the node is not paused for the disk
    And when the disk has room for one more build again the node is not told so

  @id:delivery-owing-work-is-woken @unit
  Scenario: A delivery the user sent back is woken while the disk is short like a task in progress
    Given task "t-a" whose delivery the user sent back with changes to make
    And the disk has less room than one more build needs
    When the turn of its node ends with no result, no question and nothing it waits on
    Then Alondra wakes the node, while the disk is still short
    And the turn is counted as a stop

  @id:orchestrator-instructs @unit
  Scenario: The orchestrator tells the stopped node what to do
    Given task "t-a" whose node stopped, with its stall case "stalled-t-a-1" open
    When the orchestrator settles "stalled-t-a-1" with the instruction "Run the suites of the rules crate only"
    Then the node of "t-a" gets a turn with "Run the suites of the rules crate only"
    And "stalled-t-a-1" is answered

  @id:user-goes-on @unit
  Scenario: The user lets the task go on
    Given staged task "t-a" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "go-on" with the note "Free space in the build cache first"
    Then the stage the task was in starts again with "Free space in the build cache first"
    And the count of stops of "t-a" starts again

  @id:user-reviews-as-is @unit
  Scenario: The user reviews the pull request as it is
    Given staged task "t-a" with its open pull request "example/repo#7" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "review-as-is"
    Then the delivery card of "example/repo#7" reaches the user and says it was not validated
    And no validator starts for "t-a"

  @id:user-cancels @unit
  Scenario: The user cancels from that card
    Given staged task "t-a" titled "Fix refunds" with its open pull request "example/repo#7" waiting for the user on the card of a node that stopped past the limit
    When the user chooses "cancel"
    Then "t-a" is cancelled
    And Alondra closes "example/repo#7" on GitHub with the comment "Cancelled in Alondra: Fix refunds"

  @id:stored-close-option @unit
  Scenario: A stall case stored by version 0.3.72 with the option to close
    Given the state stored by version 0.3.72 holds the open stall case "stalled-t-a-1" of task "t-a" with the options to instruct and to close
    When Alondra reads that state and the orchestrator settles "stalled-t-a-1" with close
    Then it is refused with "stall_never_closes"
    And "t-a" is not cancelled
