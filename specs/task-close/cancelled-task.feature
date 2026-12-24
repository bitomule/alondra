@spec:task-close.cancelled-task
Feature: A cancelled task starts no host and offers no crash report for its own end
  A task can be cancelled while Alondra is taking its execution over, because its host ended or
  the daemon started again. From the cancel on, the task only closes: a takeover already under way
  steps aside without starting a host, and the user is asked nothing about it. The end of the host
  a cancel stops is no failure, so it offers no crash report. A failure from before the cancel is
  still one a crash report explains, and a task opened again reports its failures as any other.

  @id:cancel-during-takeover @unit
  Scenario Outline: A cancel that lands during a takeover starts no host
    Given task "t1" with a message its ended host never took, and a takeover of it that <moment>
    When the user cancels "t1"
    And the takeover goes on
    Then "t1" has as many hosts started as before the cancel
    And "t1" is cancelled at the first look of the close
    And "t1" offers no crash report and has no open card about a lost host

    Examples:
      | moment                                     |
      | waits for its turn                         |
      | already reserved the owner of the new host |
      | is about to replace the ended host         |

  @id:open-turn-not-taken-over @unit
  Scenario: A task cancelled in the middle of a turn is not taken over
    Given task "t1" with a turn open
    And the user cancelled "t1", whose node still has to close
    When a takeover of "t1" is recorded
    Then it is refused as a task that is closing
    And the history of "t1" is the same as before

  @id:no-report-for-the-cancel @unit
  Scenario: The end of the host a cancel stops offers no crash report
    Given task "t1" with a running host and no failure
    And the user cancelled "t1"
    When the host of "t1" ends
    Then "t1" offers no crash report

  @id:earlier-failure-still-reported @unit
  Scenario: A failure from before the cancel is still offered
    Given task "t1" whose session ended on its own, which offers a crash report
    When the user cancels "t1"
    Then "t1" offers the crash report of the session that ended on its own

  @id:reopened-task-reports-again @unit
  Scenario: A cancelled task opened again offers the report of its next failure
    Given task "t1" that the user cancelled and opened again, with a new host running
    When the session of "t1" ends on its own
    Then "t1" offers the crash report of the session that ended on its own
