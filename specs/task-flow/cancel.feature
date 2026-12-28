@spec:task-cancel.cancel
@decision:a-cancelled-task-closes-its-open-pull-request
Feature: Cancelling a task ends it
  A cancel the orchestrator sends ends the task whenever it is accepted: the agent working
  on it stops, a change of role it owes or has started is dropped, and no new agent of any
  stage takes it afterwards. An open pull request the task has not delivered yet is closed
  on GitHub, as when the user cancels. A cancel that cannot apply is refused with a code
  that says why and changes nothing; it is never answered as if it had worked. A node that
  stops is never cancelled for it: that is task-flow.stall.

  @id:cancel-in-validation @unit
  Scenario: The orchestrator cancels a staged task while its validator works
    Given staged task "t-a" titled "Fix refunds" whose validator works on round 1 of its open pull request "example/repo#7"
    When the orchestrator cancels "t-a"
    Then "t-a" is cancelled
    And the reply holds the line "Task t-a is cancelled; Alondra closes its pull request example/repo#7 on GitHub."
    And Alondra closes "example/repo#7" on GitHub with the comment "Cancelled in Alondra: Fix refunds"
    And the node of the validator is closed and its host ends
    And "t-a" owes no change of role
    And no card is raised for the user in that step

  @id:validated-pr-closed @unit
  Scenario: An open pull request already validated is closed too
    Given staged task "t-a" whose open pull request "example/repo#7" is validated and not yet delivered
    When the orchestrator cancels "t-a"
    Then "t-a" is cancelled
    And Alondra closes "example/repo#7" on GitHub
    And no delivery card is raised for "example/repo#7"

  @id:owed-change-dropped @unit
  Scenario: A change of role the task owes is dropped
    Given staged task "t-a" that owes a change of role to a new validator not yet started
    When the orchestrator cancels "t-a"
    And Alondra looks for the changes of role it owes
    Then "t-a" owes no change of role
    And Alondra starts no change of role for "t-a"
    And "t-a" has as many executions as before the cancel

  @id:started-change-aborted @unit
  Scenario Outline: A change of role already under way is aborted
    Given staged task "t-a" whose change of role to a new validator has reached <phase>
    When the orchestrator cancels "t-a"
    And Alondra advances that change
    Then the change ends as aborted
    And no new agent is admitted for "t-a"
    And the host of the agent the change started from ends

    Examples:
      | phase             |
      | requested         |
      | draining          |
      | the source fenced |
      | the context ready |

  @id:admitted-agent-stopped @unit
  Scenario: A new agent the change already admitted is stopped
    Given staged task "t-a" whose change of role admitted a new validator that has not finished its first turn
    When the orchestrator cancels "t-a"
    Then "t-a" is cancelled
    And the node of the new validator is closed and its host ends

  @id:restart-keeps-cancel @unit
  Scenario: A restart in the middle of the change keeps the cancel
    Given staged task "t-a" cancelled while its change of role had reached the context ready
    And Alondra restarts before that change advanced again
    When Alondra resumes the change
    Then the change ends as aborted
    And no new agent is admitted for "t-a"

  @id:second-cancel-refused @unit
  Scenario: A second cancel is refused
    Given staged task "t-a" that the orchestrator cancelled and whose node is still closing
    When the orchestrator cancels "t-a" again
    Then it is refused with "task_not_active"
    And the state is unchanged

  @id:delivered-pr-refused @unit
  Scenario: A pull request the task delivered waits for the user
    Given staged task "t-a" whose pull request "example/repo#7" waits for the user on its delivery card
    When the orchestrator cancels "t-a"
    Then it is refused with "open_pr_delivered"
    And "t-a" and "example/repo#7" are unchanged

  @id:unanswered-user-message-refused @unit
  Scenario: A message of the user the task has not answered
    Given staged task "t-a" with its open pull request "example/repo#7" and a message of the user its node has not answered
    When the orchestrator cancels "t-a"
    Then it is refused with "pending_user_message"
    And "t-a" owes no change of role it did not owe before

  @id:stored-delivery-cancelled @unit
  Scenario: A close an older version left delivering is cancelled
    Given the state stored by version 0.3.72 holds staged task "t-a", closed by the orchestrator, whose pull request "example/repo#7" waits to be delivered
    When the orchestrator cancels "t-a"
    Then "t-a" is cancelled
    And Alondra closes "example/repo#7" on GitHub

  @id:stall-close-in-validation @unit
  Scenario: Closing the case of a stopped validator never cancels the task
    Given staged task "t-a" with its open pull request "example/repo#7" whose validator stopped, with its stall case "stalled-t-a-1" open
    When the orchestrator settles "stalled-t-a-1" with close and the result "The validator cannot run the suites"
    Then it is refused with "stall_never_closes"
    And the refusal says that a task is cancelled on purpose with cancel_task
    And "t-a", "example/repo#7" and "stalled-t-a-1" are unchanged

  @id:alondra-closes-past-limit @unit
  Scenario: Past the limit of stops Alondra does not cancel the task, it waits for the user
    Given staged task "t-a" titled "Fix refunds" with its open pull request "example/repo#7" whose validator stopped more times than the limit allows
    When Alondra settles its last stall case
    Then "t-a" is not cancelled
    And "example/repo#7" is neither closed nor delivered
    And the node of the validator is stopped and its host ends
    And "t-a" owes no change of role and no new agent starts for it
    And the user gets one card for "t-a" with what it lacks, the last message of its node and the options "go-on", "review-as-is" and "cancel"

  @id:stall-close-after-delivery @unit
  Scenario: A node that stops while its delivery waits for the user
    Given staged task "t-a" whose pull request "example/repo#7" waits for the user on its delivery card, and whose node stopped more times than the limit allows
    When Alondra settles its last stall case
    Then "t-a" still waits for the user on that delivery card
    And no other card is raised for "t-a"
