@spec:daemon-memory.ended-journals
@decision:ended-tasks-live-on-disk
Feature: An ended task's journal stays on disk
  A done or cancelled task keeps its final state in memory and leaves its journal of events on
  disk. The journal is read again only when the task is reopened, so a task that wrote 110,000
  events costs the daemon's memory the same as one that wrote ten.

  @id:ended-journal-holds-no-memory @unit
  Scenario: Ended tasks' events take no memory once loaded
    Given the realistic HOME, whose ended tasks hold 374,000 events
    And the same HOME with each ended task's journal cut to its last 3 events
    When the domain is opened on each
    Then the bytes kept allocated on the realistic HOME are at most 1 MB above those of the cut HOME

  @id:task-ending-releases-journal @unit
  Scenario: A task that ends releases its events
    Given the running task "Echo" with 5,000 events in memory
    When "Echo" is done
    Then the bytes kept allocated drop by at least 90% of what its 5,000 events took

  @id:reopened-task-reads-its-journal @unit
  Scenario: A reopened task goes on from the state its whole journal left
    Given the task "Echo" ended with 500 events and its journal released from memory
    When "Echo" is reopened and told "Go on"
    Then "Echo" runs with the same lifecycle state as a daemon that kept its 500 events in memory
    And its next event is number 501

  @id:restart-keeps-ended-journal-on-disk @unit
  Scenario: After a restart an ended task is loaded without its events and still reopens
    Given the task "Echo" ended with 500 events
    When the daemon restarts, opens the domain and reopens "Echo"
    Then "Echo" runs with the same lifecycle state as before the restart
