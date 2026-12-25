@spec:session-recovery.bounded-recovery
@decision:recovery-never-repeats-without-end
Feature: The recovery of a session never repeats without end
  A host is silent only when it was handed an input and wrote nothing for it. A message Alondra
  keeps back, because a question of the task waits for the user, was never handed: its host is
  healthy, is not stopped and counts no failure, and the message reaches the same session once the
  user answers. A blocking question any session of the task asked is what the task waits for, so a
  later session that rests on it is not told to go on.
  When sessions do keep failing, the new sessions that replace them are counted across sessions. A
  new session proves nothing with the turn it starts with, since every new session can run that
  one: only a result of a later turn of the same session sets the count back to 0. After 2 new
  sessions in a row the next loss starts no other, and the task goes to the state "cannot_start",
  with its case for the orchestrator. A live host that is ended while it is taken over and is found
  lost again is a failed takeover, counted like any other, and never another look with no end. Each
  attempt is written in the log of Alondra with its number and its cause.

  @id:kept-message-is-no-silence @unit
  Scenario: A message kept back while a question waits for the user ends no host
    Given task "t1" whose session "s1" asked the user the blocking question "Which account?" and rests with its host alive
    And the message "Add the test" from the orchestrator is kept for "t1" until the user answers
    When 3600 seconds pass and the host writes nothing
    Then the same host is alive and 0 failures in a row are counted
    And when the user answers "Work", session "s1" gets "Add the test" and "Work" exactly once each

  @id:earlier-session-question-is-the-wait @unit
  Scenario: A new session that rests on the question an earlier session asked is not told to go on
    Given session "a" of task "t1" asked the user the blocking question "Which account?"
    And session "a" ended and session "b" holds task "t1", whose pull request #7 is open and not presented
    When a turn of session "b" ends with nothing else under way
    Then "t1" waits for the user on "Which account?"
    And session "b" is told nothing until the user answers

  @id:new-sessions-are-bounded @unit
  Scenario Outline: New sessions in a row stop after 2
    Given task "t1" whose session cannot go on, and whose every new session completes the turn it starts with
    And <what happens next>
    When "t1" is given a message after each of those turns
    Then exactly 2 new sessions start for "t1" and the log of Alondra names each one as 1 of 2 and 2 of 2 with its cause
    And the next loss leaves "t1" in the state "cannot_start", with a case for the orchestrator that says 2 new sessions in a row could not go on
    And its line reads "No arranca · Alondra lo revisa" in Spanish and "Cannot start · Alondra is looking into it" in English
    And the user has no card about "t1"

    Examples:
      | what happens next                                                           |
      | every host that resumes one of its sessions writes nothing for its message  |
      | the transcript of each of its sessions is gone when a host has to resume it |

  @id:later-turn-sets-the-count-back @unit
  Scenario: A later turn of a new session sets the count back
    Given task "t1" in its second new session in a row
    When that session gives the result of a turn a later message started
    Then 0 new sessions in a row are counted
    And when 3 hosts in a row that resume that session fail, a new session starts

  @id:count-reads-back @unit
  Scenario: The count of new sessions survives a restart and older state reads as 0
    Given task "t1" stored with 1 new session in a row, and task "t2" stored by version 0.3.112
    When Alondra starts
    Then "t1" has 1 new session in a row and "t2" has 0

  @id:adopted-host-lost-again @unit
  Scenario Outline: A live host found lost again is a failed takeover
    Given task "t1" whose live host is ended each time Alondra takes it over because <why>, and is found live again right after
    When Alondra takes "t1" over
    Then each takeover ends that host once, fails when it finds it lost again and is written in the log of Alondra with its cause
    And after 6 failed takeovers in a row "t1" is in the state "cannot_start", with a case for the orchestrator that holds that cause
    And Alondra still answers and the user has no card about "t1"

    Examples:
      | why                                              |
      | it says its native process was lost              |
      | its process is gone while its endpoint answers   |
