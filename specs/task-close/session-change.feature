@spec:task-close.session-change
Feature: A task that closes while it changes session closes once the change is done
  A delivered task whose work merged may be moving to a new session when its close starts: the
  close's own request wakes it, and a conversation whose prompt cache expired starts a new session
  instead of resuming. While that change runs, Alondra itself holds the folder of the earlier
  host as the proof that the host ended. The close does not try to take that host over: it waits
  for the change to end, then ends the host the task has at that moment, as soon as that host's
  turn ends. It never waits 300 seconds for this and never records it as a failed close.

  @id:close-waits-for-the-change @unit
  Scenario: A close that starts during the task's change of session closes once the change is done
    Given delivered task "t1" whose pull request #7 merged
    And Alondra moves "t1" to a new session because its prompt cache expired
    When the close of "t1" reaches its host before that change is done
    Then the close does not take over the host of the earlier session
    And when the change is done and the new session's turn ends, the close ends the new session's host
    And "t1" is closed with no close attempt recorded as failed

  @id:close-after-the-change-is-aborted @unit
  Scenario: A close that waits for a change that is aborted closes the task
    Given delivered task "t1" whose close waits for its change of session
    When that change is aborted before its new host starts
    Then the close ends the host of "t1" and "t1" is closed
    And no close attempt is recorded as failed

  @id:close-ends-after-the-turn @unit
  Scenario: A close whose task is in a turn ends its host when that turn ends
    Given delivered task "t1" whose node is in a turn when its close reaches its host
    When that turn ends
    Then the close ends the host of "t1" at that moment and "t1" is closed
    And the close did not wait 300 seconds for another attempt

  @id:held-by-alondra-is-named @unit
  Scenario: A host folder Alondra itself holds is named so in the close's failure
    Given the folder of a host of "t1" whose lock only the daemon holds
    When an attempt to end that host fails because its lock is still held
    Then the failure reads "the host lock of" followed by that folder and "is held by Alondra itself"
    And the failure does not read "0 holder(s) ended"
