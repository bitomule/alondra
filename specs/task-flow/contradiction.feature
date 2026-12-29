@spec:node-contradiction.contradiction
@decision:host-state/a-stopped-node-is-never-closed
Feature: A node stuck on what Alondra could not apply recovers by facts, never by time
  What a node's provider reported and Alondra could not apply (a turn end the domain refused,
  an observation discarded whole, a provider result the adapter could not read, a lost
  transport) is recorded on the task's lifecycle instead of only in a log. When it contradicts
  what the lifecycle expects, which today is a turn end while the lifecycle still holds that
  turn open, the lifecycle recovers on its own: the first time it ends the open turn and wakes
  the node, the second time in a row a host that resumes the same session replaces the current
  one, and the third time in a row the orchestrator gets a stall case. Progress of the task
  between two contradictions starts the count again. No timer, deadline or elapsed time takes
  part in it, and none of it opens a card for the user.

  @id:first-closes-and-wakes @unit
  Scenario: A turn end the lifecycle could not apply ends the open turn and wakes the node
    Given task "t" whose node runs turn "turn-1"
    When Alondra records that the provider ended a turn it could not apply
    Then the lifecycle records the contradiction "turn_end_unapplied" with the recovery "close_turn"
    And turn "turn-1" ends and the node is woken with the line "Alondra could not read how your last turn ended, so it ended that turn for you."
    And the user has no new card

  @id:second-replaces-host @unit
  Scenario: The second contradiction in a row gives the node a host that resumes its session
    Given task "t" whose open turn was ended once by a contradiction
    And its woken node runs turn "turn-2"
    When Alondra records again that the provider ended a turn it could not apply
    Then the lifecycle records the contradiction with the recovery "replace_host"
    And the task's owner replaces its host with one that resumes the same session
    And once the old host ended, the resumed session receives what it goes on with
    And the user has no new card

  @id:third-opens-the-orchestrator-case @unit
  Scenario: The third contradiction in a row is a stall case for the orchestrator
    Given task "t" whose node had two contradictions in a row, the second one recovered with a new host
    And its node runs turn "turn-3"
    When Alondra records a third time that the provider ended a turn it could not apply
    Then the lifecycle records the contradiction with the recovery "open_case"
    And turn "turn-3" ends without a wake
    And the orchestrator has an open stall case for "t" whose text says Alondra could not apply how the node's turns ended
    And the user has no new card

  @id:progress-starts-again @unit
  Scenario: Progress between two contradictions starts the count again
    Given task "t" whose open turn was ended once by a contradiction
    And its woken node starts work of its own, and the provider ends its next turn
    When Alondra records that the provider ended a later turn it could not apply
    Then the lifecycle records the contradiction with the recovery "close_turn"

  @id:progress-never-opens-a-case @unit
  Scenario: Contradictions separated by progress never open a case
    Given task "t" whose node goes through 1 to 7 rounds, each a contradiction followed by a turn the provider ends
    When the rounds are recorded
    Then every contradiction is recovered with "close_turn"
    And no stall case is opened

  @id:evidence-without-contradiction @unit
  Scenario: Evidence that contradicts nothing is recorded and changes nothing else
    Given task "t" whose node runs turn "turn-1"
    When Alondra records a lost transport and then an observation it could not read
    Then the lifecycle records each as "evidence_unapplied" with "transport" and "unreadable"
    And turn "turn-1" is still running
    And when a turn end it could not apply arrives with no turn open, it is recorded as "evidence_unapplied" with "turn_end" and the task's activity is unchanged

  @id:only-alondra-records @unit
  Scenario: Only Alondra records what it could not apply
    Given task "t" whose node runs turn "turn-1"
    When the task's node sends the record of unapplied evidence
    Then it is refused with "forbidden" and the lifecycle is unchanged
    And evidence Alondra records for another execution of the task is refused too

  @id:records-read-back @unit
  Scenario: The new records read back as written
    Given a lifecycle journal holding "evidence_unapplied" and "contradicted" records
    When each record is written and read again
    Then each record reads back equal to what was written

  @id:discarded-observation-ends-the-turn @unit
  Scenario: An observation discarded whole that held the end of the running turn still ends it
    Given task "t" whose node runs turn "turn-1" on its provider's host
    When the observation holding the end of "turn-1" is discarded because the adapter refuses it
    Then the lifecycle records the contradiction "turn_end_unapplied" with "close_turn" followed by the end of "turn-1"

  @id:claude-result-of-another-input @unit
  Scenario: A Claude result that names no input of the open turn ends that turn, with no card
    Given a Claude node whose host reports a result naming an input that is not the open turn's
    When the scenario runs until the node is woken
    Then the node is woken with the line "Alondra could not read how your last turn ended"
    And the user's inbox has no card

  @unit
  Scenario: The turn Claude opens when a subagent ends is read to its end
    Given a Claude node whose turn ended while a subagent it started was still working
    And the subagent then ran a command and waited for it until it ended
    When the subagent ends, Claude opens a turn for it, and the result of that turn names the subagent
    Then that turn ends as completed and the node is woken with the line "Your turn ended without a result"
    And the user's inbox has no card

  @unit
  Scenario: A Claude turn opened by several finished works ends with a result that names any of them
    Given a Claude node with no turn open whose background works "run-1" and "run-2" both ended
    When Claude opens one turn for them and its result names "run-1" or "run-2"
    Then that turn ends as completed
    And a result that names "run-3" is refused as one Alondra cannot read

  @id:refused-turn-end @unit
  Scenario: A turn end the domain refuses whole ends the turn, with no card
    Given a Claude node whose next turn end the domain refuses, boundary and runtime fact alike
    When the scenario runs until the node is woken
    Then the node is woken and the user's inbox has no card

  @id:codex-unknown-status @unit
  Scenario: A Codex turn that completes with a status Alondra cannot read ends the turn, with no card
    Given a Codex node whose running turn completes with status "paused"
    When the scenario runs until the node is woken
    Then the node is woken and the user's inbox has no card

  @id:three-in-a-scenario @unit
  Scenario: Three unreadable turn ends in a row wake, replace the host, then open the case
    Given a Claude node whose first host ends two turns unreadably and whose second host ends a third one the same way
    When the scenario runs
    Then a second host resumed the session, the orchestrator has a stall case for the task, and the user's inbox has no card

  @id:merged-resting-node-taken-over-once @unit
  Scenario: The merge of a resting node's delivery takes its session over once
    Given a Claude node that delivered its pull request and rests with its host closed
    When the user merges the pull request
    Then one host resumes the session for the cleanup message, the task closes, and no card "host-lost" was ever opened

  @id:orchestrator-skips-the-case @unit
  Scenario: A case the orchestrator leaves unsettled is settled when its turns end, with no time passing
    Given a Claude node whose three unreadable turn ends in a row opened a stall case for the orchestrator
    When a turn of the orchestrator ends with the case unsettled, and the next turn, which read the reminder, ends with it still unsettled
    Then the case is closed and the node is told "Nobody settled why you stopped. Go on with your task; if you cannot, ask the user or deliver what you have."
    And the scenario advanced no virtual time and the user's inbox has no card
