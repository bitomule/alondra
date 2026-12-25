@spec:session-recovery.never-starts
@decision:a-session-is-resumed-only-when-it-can-open
@decision:a-host-never-ends-silent
Feature: A session Claude never starts in is replaced by a new one, and then Alondra takes the case
  Even when the folder and the transcript are there, Claude may never start in a resumed
  session: each new host fails before Claude says anything. After 3 failures in a row Alondra
  records a typed fact, the resumed session never started, and the task goes on in a new session
  that inherits its mission, approved plan, branch and pull requests. When the new session fails
  3 times in a row too, the task goes to the state "cannot_start": it lends its slot, as every task
  nobody can move, so it does not count as working and another task may work meanwhile. It is not in
  the queue, and the orchestrator owns a case with the last errors of each host. It tries again
  once on each event that may have changed the cause, at once and in the slot it owns. The user gets
  no card for any of this; a signed-out account and a full disk keep their own way out.
  A new session cannot be prepared while the account no longer offers the task's model or effort:
  asking again would not help, so the task goes to "cannot_start" at the first refusal and keeps
  its model, and a reading of the catalog that offers it again is one of those events.

  @id:resumed-never-starts-goes-anew @unit
  Scenario: A resumed session Claude never starts in is replaced by a new session without a card
    Given task "t1" with session "s1", its folder and its transcript on disk
    And Claude never says anything in a host that resumes "s1"
    When 3 hosts in a row that resume "s1" fail before Claude said anything
    Then the lifecycle records the fact "resumed_session_never_started" for "s1"
    And the next host starts a session other than "s1" with the handover as its first input
    And the task reads "Sesión nueva: Claude no arrancaba en la anterior" in Spanish and "New session: Claude did not start in the earlier one" in English
    And no host resumes "s1" again and the user has no new card

  @id:delivered-resting-task @unit
  Scenario: A delivered task resting with its host closed whose session never starts goes on anew when the user writes to it
    Given task "t1" that delivered pull request #7 and rests with its host closed
    And Claude never says anything in a host that resumes its session
    When the user tells "t1" "Rename the column to Amount"
    Then after 3 failed hosts a new session starts in the task's folder
    And its first input holds the handover, pull request #7 and the text "Rename the column to Amount"
    And the user has no card about "t1"

  @id:new-session-never-starts-cannot-start @unit
  Scenario: A new session Claude never starts in either goes to Alondra's case
    Given the limit of working tasks is 1
    And task "t1" titled "Publicar la versión" owns the slot and task "t2" waits for a slot
    And Claude never says anything in any host of "t1"
    When 3 hosts resume its session in a row, and then 3 hosts of its new session in a row, all fail before Claude said anything
    Then "t1" is in the state "cannot_start", still owns its slot and is not in the queue
    And "t2" gets a slot and the gate counts 1 of 1 working
    And its line reads "No arranca · Alondra lo revisa" in Spanish and "Cannot start · Alondra is looking into it" in English
    And the orchestrator owns an open case for "t1" holding the last errors of each of those 6 hosts
    And the user has no card about "t1"

  @id:new-session-cancelled-cannot-start @unit
  Scenario: A new session cancelled before any host starts goes to Alondra's case with its cause
    Given task "t1" whose session "s1" cannot open, so Alondra asks for a new session with the handover
    When that change is cancelled with the cause "could not prepare the handover" before any host starts
    Then "t1" is in the state "cannot_start"
    And the orchestrator's case for "t1" holds "could not prepare the handover"
    And the user has no card about "t1"
    And no host resumes "s1"

  @id:cannot-start-tries-again @unit
  Scenario Outline: A task that cannot start tries again once on each event that may change its cause
    Given task "t1" in the state "cannot_start" that owns its slot
    When <event>
    Then exactly one new attempt of "t1" goes on in its slot, without waiting for its turn

    Examples:
      | event                                         |
      | Alondra starts after an update                |
      | the account of "t1" changes                   |
      | the user writes "Sigue" to "t1"               |
      | the orchestrator asks "t1" to try again       |

  @id:stopped-on-changed-catalog-recovers @unit
  Scenario: A task version 0.3.112 stopped on a changed catalog starts by itself after the update
    Given task "t1" in the state "cannot_start" after 6 starts that failed with "The native model catalog changed; refresh the requested model"
    When Alondra starts after an update
    Then a new session of "t1" starts with its model from the latest reading of the catalog and the user has no card

  @id:model-gone-cannot-start-at-once @unit
  Scenario: A model the account no longer offers stops the new session at once and is kept
    Given task "t1" resting with model "m1", whose account's catalog no longer offers "m1", and the transcript of its session is missing
    When the user tells "t1" "Now the changelog."
    Then "t1" is in the state "cannot_start" after 1 failed start whose error holds "m1 is not advertised by this account"
    And no host starts with another model, "t1" keeps "m1" and the user has no card about "t1"

  @id:model-offered-again-tries-again @unit
  Scenario: A task stopped for a model its account offers again tries once more by itself
    Given task "t1" in the state "cannot_start" because its account no longer offered "m1"
    When a reading of the account's catalog offers "m1" again
    Then exactly one new session starts for "t1" with "m1", without the user or the orchestrator doing anything

  @id:full-disk-waits @unit
  Scenario: A folder that cannot be recreated because the disk is full waits for the disk without a card
    Given task "t1" whose folder was deleted and whose disk is full
    When a host would launch for "t1"
    Then "t1" waits for room on that disk and the user has no card about it
    And when the disk has room the folder is recreated and a new session starts

  @id:external-causes-keep-try-again @unit
  Scenario Outline: A stop whose cause the user fixes outside Alondra keeps "Try again"
    When task "t1" whose host stopped because <cause>
    Then its card offers "Reintentar" and "Cancelar la tarea"

    Examples:
      | cause                                |
      | its Claude account is not signed in  |

  @id:silent-hosts-reset @unit
  Scenario: A host in which Claude speaks resets the count of silent hosts
    Given task "t1" whose last 2 hosts that resumed "s1" failed before Claude said anything
    When the next host resumes "s1" and Claude answers
    Then the task keeps session "s1" and no new session is recorded
    And 2 later failed hosts in a row do not start a new session
