@spec:requested-changes.changes-requested
Feature: A delivery the user sent back for changes no longer waits for the user
  A user who requests changes on a delivered result, from the app or the terminal, makes the delivery
  stop counting as waiting for their review. The task is running, and it reads as working for as
  long as its node works on the changes: in a turn, or in a command the node started and left
  running after its turn ended. Every place that says what a task does says the same: the task's
  state, the app's task list and the detail of the task, and the overview the orchestrator reads.
  Once the node presents a result again, the task is back in review with that new delivery. The
  state is derived from the delivery's feedback and the node's session: nothing new is stored, so
  what older versions stored reads as before. A reply on the result is not a request for changes
  and is outside this spec.

  @id:leaves-review @unit
  Scenario: Requesting changes takes the task out of review
    Given a task whose node presented a pull request as its result and whose delivery waits for the user's review
    When the user requests changes on that delivery
    Then the task's state is "running"
    And the orchestrator's overview gives the task the activity "working"
    And the delivery is not counted as waiting for the user's review

  @id:works-behind-its-own-command @unit
  Scenario: Changes the node works on in a command it left running keep the task working
    Given a task whose user requested changes on its delivery
    And its node took the request in a turn, started a command in the background and ended the turn
    When the command is still running
    Then the task's state is "running"
    And the orchestrator's overview gives the task the activity "own_work"
    And the task list of the app counts the task among those that work and among none of those that wait
    And the detail of the task says "Making changes"
    And no screen says the result waits for the user's review

  @id:presents-again-returns-to-review @unit
  Scenario: A new result puts the task back in review
    Given a task whose user requested changes on its delivery and whose node works on them
    When the node presents its result again
    Then the task's state is "for_your_review"
    And the new delivery is the one that waits for the user's review
