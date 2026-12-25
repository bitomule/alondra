@spec:session-recovery.host-outcome
@decision:a-host-never-ends-silent
Feature: Every end of a host has a typed outcome and its own way on, never a card
  A host that ends without the final result of its turn has failed, even when it exits with code
  0, and the lifecycle records that as a typed outcome in the same step that records the host dead.
  The task keeps the slot it owns, and its next host takes the input still owed. Each
  outcome has its own way on: a session that is not there goes on in a new session with a
  handover, a folder that is gone gets one back, and an unknown failure tries again. Failures in a
  row are counted, a start that never ran included, and so is a host Alondra stopped because it
  wrote nothing; only a restart of Alondra does not count. Liveness has three values: alive, dead
  and unknown. A dead host never counts as a live one. Only a proved death lets another host start
  or the folder go; an unknown host is settled by the next
  report of its owner or by the absence of its process. A start of Alondra serves messages before it
  has taken its hosts over: what arrives meanwhile waits for that takeover and is no failure of a
  host. A replacement cut before its new host started is taken up from the host that had ended, in
  the same session. A session Claude already keeps a transcript of is resumed, never started again,
  even when no host reported that it opened. The end of a host says what its Claude wrote on its
  error output. None of this opens a card for the user.

  @id:exit-without-result-is-a-failure @unit
  Scenario: A host that exits with code 0 without a result has failed
    Given task "t1" that owns a slot and whose host was handed the input "Sigue con la fase 2"
    When the host exits with code 0 before giving a result for that input
    Then the lifecycle records the outcome "ended_without_result" for that host
    And in that same step "t1" has no live host, "Sigue con la fase 2" is still owed and 1 failure in a row is counted
    And "t1" still owns its slot
    And the user has no card about "t1"

  @id:missing-session-goes-anew @unit
  Scenario: A session that is not there goes on in a new session at once
    Given task "t1" with session "s1"
    When a host told to resume "s1" reports the outcome "session_missing"
    Then the next host starts a session other than "s1" with the handover as its first input
    And "s1" is recorded as missing and no host resumes it again
    And the user has no card about "t1"

  @id:never-run-start-counts @unit
  Scenario: A start that fails before its process runs counts as a failure
    Given task "t1" that owns a slot, with no failure in a row
    When its host cannot be spawned
    Then "t1" has no live host and 1 failure in a row is counted
    And "t1" still owns its slot

  @id:what-counts @unit
  Scenario Outline: What counts as a failure in a row
    Given task "t1" with no failure in a row
    When its host ends because <cause>
    Then <count> failure in a row is counted

    Examples:
      | cause                                                  | count |
      | Alondra stopped it after it wrote nothing for its input | 1     |
      | it exited with code 0 without a result                  | 1     |
      | Alondra restarted                                       | 0     |

  @id:speaking-resets @unit
  Scenario: A host that gives a result resets the count
    Given task "t1" with 2 failures in a row
    When its next host gives the result of its turn
    Then "t1" has 0 failures in a row

  @id:unknown-liveness-frees-nothing @unit
  Scenario: A host whose liveness is unknown keeps its slot and its folder until a fact settles it
    Given Alondra restarted while the host process of task "t1" still exists and its owner has not attached yet
    When the admission gate and the worktree sweep run
    Then "t1" holds its slot with liveness "unknown" and its folder is on disk
    And no other host starts for "t1"
    And when the owner attaches and the host reports that it exited, the host of "t1" is recorded dead

  @id:gone-process-is-dead @unit
  Scenario: A host whose process is gone is dead without waiting
    Given Alondra restarted and the host process of task "t1", which owns a slot, no longer exists
    When Alondra starts
    Then the host of "t1" is recorded dead
    And "t1" still owns its slot

  @id:old-stop-cards-close @unit
  Scenario: A stop card written by version 0.3.102 closes after the update and its task goes on
    Given task "t1" with an open card written by version 0.3.102 that says its work folder could not be made again and offers only "Cancelar la tarea"
    When Alondra starts after the update
    Then that card is withdrawn
    And "t1" gets a folder and goes on in a new session with the handover
    And the user has no new card about "t1"

  @id:outcomes-read-back @unit
  Scenario: The new outcomes and states read back as written
    Given a lifecycle holding the outcomes "ended_without_result" and "session_missing", a failure count of 2 and the state "cannot_start"
    When it is stored and read again
    Then it holds the same outcomes, count and state

  @id:message-before-the-takeover @unit
  Scenario: A message that arrives while Alondra starts waits for the takeover and reaches the same session
    Given task "t1" with session "s1" whose host runs on while Alondra restarts
    And Alondra already answers and has not taken its hosts over yet
    When the user tells "t1" "Are you there?"
    Then 0 failures in a row are counted, "t1" is not in the state "cannot_start" and the user has no card about "t1"
    And once Alondra has taken its hosts over, session "s1" gets the message "Are you there?"

  @id:try-again-before-the-takeover @unit
  Scenario: A "Try again" pressed while Alondra starts is kept until the takeover
    Given task "t1" with session "s1" whose host ended because its account was refused, and its open card offers "Try again"
    And Alondra already answers and has not taken its hosts over yet
    When the user presses "Try again"
    Then the takeover of that start tries the account again and a host resumes session "s1"

  @id:cut-replacement-goes-on @unit
  Scenario: A replacement cut before its new host started goes on in the same session
    Given task "t1" with session "s1", launched with the effort "high", whose host ended
    And Alondra stopped after it set the folder of that host aside and before the new host started
    When Alondra starts
    Then a host resumes session "s1" with the effort "high"
    And the end of the first host is counted once, "t1" is not in the state "cannot_start" and the user has no card about "t1"

  @id:session-cut-before-it-opened @unit
  Scenario: A session cut after Claude wrote its transcript and before it opened is resumed
    Given task "t1" whose host ended after Claude wrote the first input in the transcript of session "s1" and before it announced that "s1" had opened
    When the next host of "t1" starts
    Then that host resumes session "s1" instead of starting it again
    And the user has no card about "t1"

  @id:end-names-its-cause @unit
  Scenario: The end of a host says what its Claude wrote before it exited
    Given task "t1" whose Claude writes "Error: Session ID s1 is already in use." on its error output and exits without a result
    When Alondra records the end of that host
    Then the recorded end and the log of Alondra hold "Error: Session ID s1 is already in use."
