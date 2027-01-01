@spec:antigravity.conformance
@decision:antigravity-reaches-google-through-agy
Feature: Antigravity holds to the providers' conformance suite
  Every provider of Alondra is held to one conformance suite: a set of
  transcripts, one per behaviour, played through the provider's own reading
  of its host's messages inside a real store, and compared with the neutral
  facts every provider must produce. The Antigravity transcripts are written
  from the Agent Client Protocol; beside them, recordings of a real agy, with
  synthetic paths and ids, are played through the same reading. The binding
  declares what ACP offers: offering input, interrupting, force stopping,
  resuming after a restart, setting the model, setting the permission mode,
  decisions and superseding a plan; no background work, compaction, MCP
  controls or resuming on another account, so the scenarios that need those
  are not played. A turn's end says whether its session can be used again
  ("reusable"). A difference from the neutral facts is allowed only when it
  is listed as a known divergence with its cause, and the suite fails once
  that divergence no longer happens, so it is removed with the fix.

  @id:simple-turn @bazel
  Scenario: One input, one turn
    Given the transcript "simple-turn"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "ModelAnswered", "TurnEnded(T1, Completed, reusable)" and "Reconciled(idle, live=[])"

  @id:several-turns @bazel
  Scenario: Two inputs one after the other
    Given the transcript "several-turns"
    When it is played
    Then each input is held, starts its own turn, is answered and ends completed and reusable, and the node is idle after each

  @id:input-during-turn-waits-for-the-prompt @bazel
  Scenario: An input sent during a turn is held as soon as the host queues it, and its prompt waits for the turn before it
    Given the transcript "input-during-turn"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "InputHeld(input-2)", "ModelAnswered", "TurnEnded(T1, Completed, reusable)", "TurnStarted(T2, input-2)", "ModelAnswered", "TurnEnded(T2, Completed, reusable)" and "Reconciled(idle, live=[])"
    And the second input is held when the host says it queued it ("alondra/inputQueued"), before the first turn ends, so Antigravity has no known divergence for "input-during-turn"

  @id:interrupt @bazel
  Scenario: An interrupted turn
    Given the transcript "interrupt"
    When it is played
    Then the turn ends "Interrupted, reusable" and the node is idle

  @id:process-dies-then-resume @bazel
  Scenario: agy dies mid-turn and the next host resumes the session
    Given the transcript "process-dies-then-resume"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "HostEnded", "InputHeld(input-2)", "TurnStarted(T2, input-2)", "ModelAnswered", "TurnEnded(T2, Completed, reusable)" and "Reconciled(idle, live=[])"

  @id:decision-survives-restart @bazel
  Scenario: A question open when agy dies is not asked again by the resumed session
    Given the transcript "decision-survives-restart"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "Asked(D1, E1, Question, message)", "HostEnded", "InputHeld(input-2)", "TurnStarted(T2, input-2)", "ModelAnswered", "TurnEnded(T2, Completed, reusable)" and "Reconciled(idle, live=[])"
    And the question outlives the process as a message: it is never settled by the process that died

  @id:finished-input-not-taken-again @bazel
  Scenario: Something agy says after a turn ended opens a turn of its own
    Given the transcript "finished-input-not-taken-again"
    When it is played
    Then after the input's turn ends, the facts are "TurnUnprompted(T2)", "ModelAnswered", "TurnEnded(T2, Completed, reusable)" and "Reconciled(idle, live=[])", and the finished input is not taken again

  @id:consumed-input-named-by-provider @bazel
  Scenario: An input agy refused before any update is dropped
    Given the transcript "consumed-input-named-by-provider"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "InputDropped(input-1)" and "Reconciled(idle, live=[])"

  @id:decisions @bazel
  Scenario: A permission and a question during a turn
    Given the transcript "decisions"
    When it is played
    Then the facts include "Asked(D1, E1, Permission, live)", "Settled(E1, answered, continued)", "Asked(D2, E2, Question, message)" and "Settled(E2, unanswered, continued)" before "TurnEnded(T1, Completed, reusable)"

  @id:fake-agy-only-does-what-agy-does @bazel
  Scenario: The fake agy refuses nothing a real agy accepts
    Given the fake agy the host's tests run
    When it is asked to authenticate with "gemini-api-key" and any key
    Then it accepts, as a real agy does
    And each assumption the fake marks where it makes it is named again inside a test that relies on it, and no test names an assumption the fake does not mark

  @id:unmeasured-behaviour-is-an-assumption @agent
  Scenario: Every behaviour of the fake agy that was never measured on a real agy is marked as an assumption, and every fault a test injects is marked as a fault
    Criteria: every behaviour of the fake that is not one of the measured facts is marked as an assumption where the fake makes it
    Criteria: a fault a test injects on purpose to exercise Alondra's own defences, such as agy ignoring SIGTERM, never answering a cancel, never replying to a method or exiting in the middle of a call, is not a claim about agy: the fake marks it where it makes it as an injected fault, not as an assumption, and makes it only when a test turns it on
    Given the fake agy the host's tests run and the facts measured on a real agy
    When the fake is read beside those facts
    Then every behaviour of the fake that is not one of the measured facts is marked as an assumption where the fake makes it
    And a fault a test injects on purpose to exercise Alondra's own defences, such as agy ignoring SIGTERM, never answering a cancel, never replying to a method or exiting in the middle of a call, is not a claim about agy: the fake marks it where it makes it as an injected fault, not as an assumption, and makes it only when a test turns it on

  @id:usage-limit-reset-is-a-divergence @bazel
  Scenario: A used-up quota ends the turn as a rate limit with its reset, as Antigravity's known divergence
    Given the transcript "usage-limit-reset"
    When it is played
    Then the facts are "Available", "InputHeld(input-1)", "TurnStarted(T1, input-1)", "ModelAnswered", "TurnEnded(T1, ApiFailed(rate_limit, status=429, resets=1790202000), reusable)" and "Reconciled(idle, live=[])"
    And this is the known divergence of Antigravity for "usage-limit-reset": agy says the quota ran out as an agent message, and ACP carries no usage window, so no "Usage" fact is reported; the reset comes from the session's log

  @id:real-agy-recordings @bazel
  Scenario: Recordings of a real agy are read without a failure
    Given recordings of real agy sessions, each naming the agy version it was recorded from, with synthetic paths and ids, holding together: "agent_thought_chunk", "agent_message_chunk", a "run_command" tool call reported "in_progress", then "pending" while agy asks permission, then "in_progress" and "completed" with exit code 1, a "write_file" call denied and reported "failed" with its output as text, a "call_mcp_tool" call to the server "alondra", an "update_steps" call, a "usage_update" carrying "_meta.antigravity.turnUsage", a "session_info_update", a "current_mode_update", a "config_option_update", an "available_commands_update", a prompt answered with "usage", and a turn the quota cut
    When each is played
    Then no recording fails to be read
    And the command's output is kept as its tool's result with exit code 1, and the denied call keeps none
    And "usage_update", "session_info_update", "current_mode_update", "config_option_update" and "available_commands_update" open no turn
    And the turn the quota cut ends "ApiFailed(rate_limit, status=429, resets=<its quotaResetTimeStamp>)" and every other turn ends "Completed"

  @id:declared-capabilities @bazel
  Scenario: The binding declares what ACP offers and nothing else
    Given the Antigravity binding
    When the capabilities it declares are read
    Then they are exactly offering input, interrupting, force stopping, resuming after a restart, setting the model, setting the permission mode, decisions and superseding a plan
    And the scenario "resume-on-other-account", which needs resuming on another account, is skipped

  @id:stale-divergence-fails @bazel
  Scenario: A known divergence that no longer happens fails the suite
    Given a scenario with a known divergence listed for a provider
    When the provider produces the neutral facts
    Then the suite fails and says to remove the entry
