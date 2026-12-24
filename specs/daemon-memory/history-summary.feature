@spec:daemon-memory.history-summary
@decision:ended-tasks-live-on-disk
@decision:ended-journals-are-summarized
Feature: The journal of a task ended more than 30 days ago is summarized on disk
  Every task keeps a journal of lifecycle events, one per step it took, and most of them are the
  turn-by-turn facts of its node. Thirty days after a task was last done or cancelled, the
  retention pass replaces those events on disk with a summary: the final state of its lifecycle,
  the revision it reached, and the few facts read again later (the nodes and executions it was
  admitted on, the questions it kept, the doubts it resent and the last failure a crash report
  explains). The task's history of states with their times, its metrics and its lasting record
  are kept apart and do not change. A summarized task reopens from its summary and goes on with
  the next revision. The space the events took is given back to the disk.

  @id:summarized-after-thirty-days @unit
  Scenario: The events of a task ended 30 days ago give way to its summary
    Given the task "Echo" was done at 10:00 on day 0 with 500 lifecycle events
    When the retention pass runs at 10:01 on day 30
    Then "Echo" keeps 0 lifecycle events and one summary at revision 500
    And the domain opens with "Echo" done, at lifecycle revision 500

  @id:kept-before-thirty-days @unit
  Scenario: A task ended less than 30 days ago, or running, keeps its events
    Given the task "Echo" was done at 10:00 on day 0 with 500 lifecycle events
    And the running task "Foxtrot" has 300 lifecycle events
    When the retention pass runs at 09:59 on day 30
    Then "Echo" still has 500 lifecycle events and no summary
    And "Foxtrot" still has 300 lifecycle events and no summary

  @id:days-count-from-the-last-end @unit
  Scenario: The 30 days count from the last time the task ended
    Given the task "Echo" was done on day 0, reopened on day 20 and done again at 10:00 on day 25
    When the retention pass runs at 10:01 on day 50
    Then "Echo" still has all its lifecycle events

  @id:days-count-from-the-last-end-2 @unit
  Scenario: The 30 days count from the last time the task ended (2)
    Given the task "Echo" was done on day 0, reopened on day 20 and done again at 10:00 on day 25
    And the retention pass runs at 10:01 on day 50
    And "Echo" still has all its lifecycle events
    When the retention pass runs at 10:01 on day 55
    Then "Echo" keeps 0 lifecycle events and one summary at its last revision

  @id:history-reads-the-same @unit
  Scenario: The task's history of states and times reads the same after the summary
    Given the task "Echo" went through planning, running, review and done, with its time in each
    When its journal is summarized
    Then the history of "Echo" lists the same states, revisions and times as before

  @id:metrics-read-the-same @unit
  Scenario: Metrics and the task's lasting record read the same after the summary
    Given the task "Echo" ended with its metrics folded and its lasting record written
    When its journal is summarized and the metrics are folded again
    Then the metrics of "Echo" and its lasting record, with its stages, are equal to those before

  @id:later-facts-kept @unit
  Scenario: What is read again about an ended task survives the summary
    Given the task "Echo" was admitted on the nodes "node-a" and "node-b" and its last host ended with a failure
    When its journal is summarized
    Then the node folders "Echo" claims are "node-a" and "node-b"
    And the failure its crash report explains is the same as before

  @id:reopened-summarized-task @unit
  Scenario: A summarized task reopens from its summary
    Given the task "Echo" ended at lifecycle revision 500 and its journal was summarized
    When "Echo" is reopened and told "Go on"
    Then "Echo" runs with the same lifecycle state as a daemon that kept its 500 events
    And its next lifecycle event is number 501

  @id:reopened-after-restart @unit
  Scenario: A summarized task reopens after a restart
    Given the task "Echo" ended at lifecycle revision 500 and its journal was summarized
    When the daemon restarts, opens the domain and reopens "Echo"
    Then "Echo" runs with the same lifecycle state as before the restart
    And its next lifecycle event is number 501

  @id:summarized-again @unit
  Scenario: A reopened summarized task is summarized again 30 days after it ends again
    Given the task "Echo" was summarized at revision 500, reopened, and done again at revision 540 on day 40
    When the retention pass runs at 10:01 on day 70
    Then "Echo" keeps 0 lifecycle events and one summary at revision 540
    And the facts kept at revision 500 are still in its summary

  @id:only-summarized-events-go @unit
  Scenario: The store refuses to delete events no summary covers
    Given the task "Echo" has a summary at revision 500 and 40 events after it
    When something deletes the event at revision 520 of "Echo"
    Then the store refuses with "lifecycle journal is retained"
    And "Echo" still has its 40 events

  @id:existing-database-upgrades @unit
  Scenario: A database written before the summary opens and keeps every event
    Given a domain database written by the previous version, with 2,000 tasks and their events
    When the new version opens it
    Then every task keeps all of its events until the retention pass summarizes it
    And deleting an event of a task with no summary is refused with "lifecycle journal is retained"

  @id:space-given-back @unit
  Scenario: The space the summarized events took is given back to the disk
    Given a domain database whose tasks ended more than 30 days ago hold 40 MB of events
    When the retention pass summarizes them and gives the space back
    Then the database file shrinks by at least 30 MB
