@spec:lost-signal.lost-signal
@decision:host-state/a-stopped-node-is-never-closed
Feature: A signal that never came is a fact, never a clock
  Four signals used to be waited out by a clock or a sweep: the owner of a working node's host
  ended, a forced stop the host never took, the turn that should read the node's finished work,
  and the end of a decision the user answered. Each is now a fact that contradicts the task's
  lifecycle: the owner's thread ended (it panicked or stopped), the stop control's receipt refused
  the forced stop, the provider said it is idle while the finished work waits to be read, or the
  host no longer lists the answered decision. The lifecycle recovers each with the same count of
  contradictions in a row as any other: its own recovery first (take the host over, end the host,
  tell the node its work ended, end the decision), then a host that resumes the session, then the
  orchestrator's case. No timer, deadline, sweep or elapsed time takes part, and none of it opens
  a card for the user.

  @id:owner-ended @unit
  Scenario: An owner that ends while its node works has the host taken over
    Given task "t" whose node runs turn "turn-1"
    When the thread that owns its host panics or stops
    Then the lifecycle records the contradiction "owner_ended" with the recovery "take_over"
    And the turn is still running, and the user has no new card

  @id:owner-ended-at-rest @unit
  Scenario: An owner that ends while its node rests contradicts nothing
    Given task "t" whose node's turn ended
    When the thread that owned its host panics
    Then the lifecycle journal of "t" is unchanged

  @id:owner-ended-escalates @unit
  Scenario: An owner that keeps ending gets a new host, then the orchestrator's case
    Given task "t" whose node runs turn "turn-1"
    When its owner ends twice, and after a new host opens its owner ends a third time
    Then the recoveries are "take_over", then "replace_host", then "open_case"
    And the orchestrator owns an open stall case for "t", and the user has no new card

  @id:force-unapplied @unit
  Scenario: A forced stop the host did not take replaces the host
    Given task "t" whose user asked to stop turn "turn-1" by force
    When the receipt of the stop control says the host did not take it
    Then the lifecycle records the contradiction "force_unapplied" with the recovery "replace_host"
    And the host's end settles the replacement and ends the forced turn
    And the user has no new card

  @id:force-unapplied-without-force @unit
  Scenario: A failed stop control with no forced stop asked contradicts nothing
    Given task "t" whose node runs turn "turn-1" and nobody asked to stop it
    When Alondra records that a forced stop was not taken
    Then the lifecycle records no contradiction and its host is not replaced

  @id:wake-untaken @unit
  Scenario: A provider idle while finished work waits to be read tells the node its work ended
    Given task "t" whose node's own work "tests" ended after its turn did, with no turn taking up its notice
    When the provider says the session is idle
    Then the lifecycle records the contradiction "wake_untaken" with the recovery "wake"
    And the node is told the text Alondra uses for work that ended
    And a second idle tells it nothing more, and the user has no new card

  @id:idle-without-unread-work @unit
  Scenario: A provider idle with no finished work waiting records nothing
    Given task "t" whose node runs turn "turn-1" with its own work "tests" running
    When the provider says it is idle during the turn, after it, and after a turn took up the work's notice
    Then the lifecycle records no contradiction

  @id:decision-gone @unit
  Scenario: An answered decision the host no longer lists ends and the turn goes on
    Given task "t" whose node runs turn "turn-1" and asked to run "ls", which the user allowed
    When its host lists that decision open, and then no longer lists it
    Then only the second state records the contradiction "decision_gone" with the recovery "abort_decision"
    And the decision ends as aborted, the turn is still running, and the user has no new card

  @id:unanswered-decision-is-not-gone @unit
  Scenario: A decision the user has not answered is never gone
    Given task "t" whose node runs turn "turn-1" and asked to run "ls"
    When its host lists no open decision
    Then the lifecycle records no contradiction

  @id:only-alondra-records @unit
  Scenario: Only Alondra records a lost signal
    Given task "t" whose node runs turn "turn-1"
    When its node sends that its owner ended, that a forced stop was not taken, or that its provider is idle
    Then each is refused with "forbidden" and the node is still working

  @id:records-read-back @unit
  Scenario: The new contradictions and recoveries read back as written
    Given a lifecycle journal holding "owner_ended", "force_unapplied", "wake_untaken" and "decision_gone" with "take_over", "wake" and "abort_decision"
    When each record is written and read again
    Then each record reads back equal to what was written

  @id:hosts-name-decisions-by-epoch @unit
  Scenario: Claude's and Codex's hosts name an open decision by the epoch Alondra gave it
    Given a host that asked for a decision Alondra recorded at an epoch
    When the host says its state before and after the decision is answered
    Then it lists that epoch while the answer is on its way, and no longer once the decision settled

  @id:no-wake-deadline @unit
  Scenario: Finished work no turn took up is never on the clock
    Given the deadlines of what a task owes
    When the clock looks at a node whose finished work waits to be read
    Then no deadline applies to it, and only a handed input has one

  @id:claude-wakes-on-idle @unit
  Scenario: A Claude node whose finished work no turn took up is told once Claude says it is idle
    Given a Claude node whose background work ended and whose notification opened no turn
    When Claude says its session is idle
    Then the node is handed the text Alondra uses for work that ended, once
    And the lifecycle records the contradiction "wake_untaken"

  @id:owner-panics-mid-turn @unit
  Scenario: An owner that panics mid-turn is taken over with no time passing
    Given a Claude node running a turn
    When the thread that owns its host panics
    Then a new owner takes the same host over and the turn's result is recorded
    And no virtual time passed, and the user's inbox has no card

  @id:work-ended-nobody-woke @unit
  Scenario: Background work whose notice no turn took up wakes the node when Claude is idle
    Given a Claude node whose background work ends after its turn did
    When Claude sends the notification and says its session is idle without opening a turn
    Then the node is handed the text Alondra uses for work that ended and answers it
    And the user's inbox has no card

  @id:force-stop-control-lost @unit
  Scenario: A forced stop the host refused gets a host that resumes the session
    Given a Claude node whose user interrupted its turn and then asked to stop it by force
    When the host refuses the forced stop
    Then Alondra ends that host and a new host resumes the same session
    And the user's inbox has no card
