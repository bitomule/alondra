@spec:session-recovery.old-cards
@decision:a-session-is-resumed-only-when-it-can-open
Feature: A stop card left by an earlier version recovers the task when answered
  Cards "Alondra could not resume its session" written by an earlier version still offer
  "Try again". After the update, answering them runs the same check as any launch, so a task
  whose folder was deleted gets it back and goes on in a new session, and a task whose saved
  conversation is gone goes on in a new session (`session-recovery.lost-conversation`). Cards
  "Claude does not start even in a new session" written by the previous version read back with
  their options. This is how tasks already stopped this way are freed by the update.

  @id:old-retry-recovers-deleted-folder
  Scenario: "Try again" on a card from an earlier version recreates the folder and starts a new session
    Given task "t1" stopped on a card "Alondra could not resume its session" with "Try again", written by an earlier version
    And its folder was deleted and its branch "worktree-t1" holds its work
    When the user answers "Try again"
    Then the folder is recreated from "worktree-t1" and a new session starts with the handover
    And the card closes and the user has no new card

  @id:old-never-starts-card-reads-back
  Scenario: A card "Claude does not start even in a new session" from the previous version keeps its options
    Given the state stored by the previous version holds task "t1" on the Claude account "Work" stopped on its card "Claude does not start even in a new session", offering "Move to “Personal”" and "Cancel the task"
    When Alondra reads that state
    Then the card is still open with the same title and options
    And answering "Move to “Personal”" moves "t1" to "Personal" in a new session with the handover

  @id:waiting-task-with-deleted-folder-starts
  Scenario: A task that waits for its first host and whose folder was deleted starts once it leaves the gate
    Given task "t1" that waits to start, whose recorded folder was deleted while it was paused
    When it leaves the gate
    Then its folder is recreated from its branch and one host starts a new session in it
    And the user has no card about "t1"
