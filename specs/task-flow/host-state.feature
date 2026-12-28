@spec:host-state.host-state
@decision:a-stopped-node-is-never-closed
Feature: A host says its own state, and a state that contradicts the lifecycle recovers by facts
  A provider's host says, as a fact, what it holds: whether a turn runs, how far its native
  process got (not started, running, stream ended, exited, failed to start), the inputs it holds,
  the last inputs it was handed, the decisions it has open and whether it is idle. It says so when
  that state changes, when its owner attaches to it, and when its owner asks with `report`, which
  Alondra does after it recorded something it could not apply. When that state contradicts what
  the task's lifecycle expects, the lifecycle recovers with the same count of contradictions in a
  row as any other: its own recovery first (end the turn the host no longer runs, hand again an
  input the host lost, or a new host that resumes the session), then a host that resumes the
  session, then the orchestrator's case. A host adopted after a restart whose storage is marked
  uncertain is replaced the same way. No timer, deadline or elapsed time takes part, and none of
  it opens a card for the user.

  @id:turn-closed-by-host @unit
  Scenario: A host that runs no turn while the lifecycle holds one open ends that turn
    Given task "t" whose node runs turn "turn-1"
    When its host says its native process runs, no turn is open and it holds no input
    Then the lifecycle records the contradiction "turn_closed_by_host" with the recovery "close_turn"
    And turn "turn-1" ends and the node is woken with a line that says its session had "no turn running"
    And the user has no new card

  @id:agreeing-state-records-nothing @unit
  Scenario: A state that agrees with the lifecycle records nothing
    Given task "t" whose node runs turn "turn-1"
    When its host says a turn is open, and then that no turn is open but it holds an input
    Then the lifecycle journal of "t" is unchanged and the node is still working

  @id:never-opened @unit
  Scenario: A native process that never got ready gets a new host
    Given task "t" admitted on a host that has not opened its session
    When its host says its native process has not started, and then that it failed to start, exited or its stream ended
    Then the first state records nothing
    And the second records the contradiction "never_opened" with the recovery "replace_host"
    And the task's owner replaces its host, and the user has no new card

  @id:input-vanished @unit
  Scenario: An input the host was handed and no longer holds goes again with the same text
    Given task "t" whose host was handed the input "Work" and has not read it
    When its host says it holds that input, then names no input, then says it was handed it and no longer holds it
    Then only the last state records the contradiction "input_vanished" with the recovery "hand_again"
    And the input is handed again under a new id with the text "Work"
    And the user has no new card

  @id:stream-ended-mid-turn @unit
  Scenario: A stream that ends or a process that exits mid-turn gets a host that resumes the session
    Given task "t" whose node runs turn "turn-1"
    When its host says the turn is open and its stream ended, or its native process exited
    Then the lifecycle records "stream_ended_mid_turn" or "native_gone" with the recovery "replace_host"
    And the turn stays open until the host ends, and the end of the host settles the replacement
    And the user has no new card

  @id:stop-asked-for @unit
  Scenario: A process that exits after the user asked to stop its turn contradicts nothing
    Given task "t" whose user asked to stop turn "turn-1" by force
    When its host says its native process exited
    Then the lifecycle records no contradiction

  @id:host-being-replaced @unit
  Scenario: A host already being replaced contradicts nothing more
    Given task "t" whose node runs turn "turn-1"
    And its host said its stream ended, so the lifecycle asked for a host that resumes the session
    When the same host says its native process exited before it ends
    Then the lifecycle records no other contradiction

  @id:host-unreliable @unit
  Scenario: A host whose storage is uncertain is replaced
    Given task "t" whose node runs turn "turn-1"
    When Alondra records that the host's storage is uncertain
    Then the lifecycle records the contradiction "host_unreliable" with the recovery "replace_host"
    And the user has no new card

  @id:escalation-without-a-turn @unit
  Scenario: An input that keeps vanishing goes again, then gets a new host, then the orchestrator's case
    Given task "t" whose host lost the input it was handed
    When the input handed again is lost too, and after a new host the one it hands is lost a third time
    Then the recoveries are "hand_again", then "replace_host", then "open_case"
    And the orchestrator owns an open stall case for "t" whose text says its host keeps "losing the message"
    And the user has no new card

  @id:only-alondra-records @unit
  Scenario: Only Alondra records a host's state, and only for the current execution
    Given task "t" whose node runs turn "turn-1"
    When the task's node sends a host state, and Alondra sends one for another execution
    Then the first is refused with "forbidden", the second is refused too, and the node is still working

  @id:records-read-back @unit
  Scenario: The new contradictions and recoveries read back as written
    Given a lifecycle journal holding every contradiction with every recovery, and evidence "storage_uncertain"
    When each record is written and read again
    Then each record reads back equal to what was written

  @id:claude-host-reports-its-state @unit
  Scenario: Claude's host says its state as an input opens a turn and its result closes it
    Given Claude's host with no session
    When it is offered an input and Claude answers it with a result
    Then the host says a turn is open with its native process running and the input among those it was handed
    And after the result it says no turn is open and it holds no input, each state said once

  @id:claude-host-reports-a-stream-that-ended @unit
  Scenario: Claude's host whose stream ends without a result keeps its turn open
    Given Claude's host running a turn
    When Claude's stream ends without a result and its process exits
    Then no state the host said reports the turn closed, and each holds the input
    And the state the host gives when asked says its native process exited with the turn still open

  @id:codex-host-reports-its-state @unit
  Scenario: Codex's host says its state as an input opens a turn, the turn completes and the process exits
    Given Codex's host with a thread
    When it is offered an input and the turn completes
    Then the host says a turn is open with the input among those it was handed
    And after the turn it says it is idle, with no turn open and no input held
    And after it closes, the state it gives when asked says its native process exited

  @id:reports-on-attach-and-when-asked @unit
  Scenario: A host says its state when its owner attaches and when it asks
    Given a Claude host that announces "host_state" among its capabilities
    When its owner attaches, and then sends `report`
    Then the host says it has no session started as soon as the owner attaches
    And it says its state again before the receipt that accepts `report`

  @id:unapplied-evidence-asks-the-host @unit
  Scenario: A turn end Alondra could not apply has the host asked for its state
    Given a Claude node whose host announces "host_state" and ends a turn with a result that names another input
    When the scenario runs until the node is woken
    Then Alondra sends the host `report` and the host answers with its state
    And the node is woken with the line "Alondra could not read how your last turn ended"
    And the user's inbox has no card

  @id:claude-stream-ends-without-result @unit
  Scenario: A Claude stream that ends mid-turn gets a host that resumes the session, with no card
    Given a Claude node whose host says its stream ended in the middle of a turn
    When the scenario runs until the second host answers
    Then a second host resumed the same session with the line "Your session was cut off when its host stopped"
    And the user's inbox has no card

  @id:adopted-host-has-no-turn @unit
  Scenario: A host adopted after a restart that runs no turn ends the turn the task counted open
    Given a Claude node running a turn when the daemon restarts
    When the restarted daemon attaches to the host and the host says no turn runs
    Then the same host is woken with the line "no turn running" and answers it
    And the user's inbox has no card

  @id:held-input-vanished @unit
  Scenario: An input lost before its turn goes again with the same text, with no card
    Given a Claude node whose host says it was handed the task's first input and no longer holds it
    When the scenario runs
    Then the host is handed "Add the CSV export" again under a new id and answers it
    And the user's inbox has no card

  @id:host-storage-uncertain @unit
  Scenario: A host adopted with uncertain storage is replaced by one that resumes the session
    Given a Claude node whose host marks its storage uncertain and lives on while the daemon restarts
    When the restarted daemon adopts the host
    Then a second host runs the task's same session and the task is still running
    And the user's inbox has no card
