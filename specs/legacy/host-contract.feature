@spec:legacy.host-contract
@decision:fake-hosts-pass-the-real-hosts-contract
Feature: The fake agent hosts send what the real ones send
  The daemon and the orchestrator talk to an agent host (Claude's, Codex's or Antigravity's) over the
  host protocol, and most tests replace the host with a fake written in Rust. A fake that drifts from
  the real host hides bugs: the real host started sending "host_state" when a client attaches and at
  every state change of a turn, the fakes never did, and the orchestrator's batches failed in
  production while every test passed. One contract pins the sequence of journaled events the real
  host sends on attach and over a whole turn, and the same contract runs against the real host and
  against its fake. The real host runs as it ships, with a scripted stand-in for the native CLI: no
  account, no network, no daemon. Both runs are in "bazelisk test //...", so a change to the real
  host that the fake does not copy fails the pull request. Two sequences are the same when they hold
  the same events in the same order with the same type and the same state fields; ids, times and
  text bodies are not compared, cursors are compared.

  @id:claude-attach
  Scenario: Attaching to the Claude host
    Given a freshly started Claude host, real or fake
    When a client attaches
    Then the host announces the capability "host_state"
    And its first journaled event, at cursor 1, is "host_state" with the unstarted state and no open turn

  @id:claude-turn
  Scenario: A whole turn on the Claude host
    Given a Claude host, real or fake, with a client attached
    When a turn is offered and the native answers with one text message and ends its stream
    Then the journaled events from cursor 2 are, in order: "host_state" with the native running and no open turn, "host_state" with the turn open and the input offered, then the answer's events each followed by a "host_state" when it changes the state
    And the last "host_state" of the turn has no open turn, and no "host_state" is required when the stream ends
    And the real host and the fake give the same sequence

  @id:codex-attach
  Scenario: Attaching to the Codex host
    Given a freshly started Codex host, real or fake
    When a client attaches
    Then the host announces the capability "host_state"
    And its first journaled event, at cursor 1, is "host_state" with the unstarted state and no open turn

  @id:codex-turn
  Scenario: A whole turn on the Codex host
    Given a Codex host, real or fake, with a client attached
    When a turn is offered and the native answers with one text message and ends it
    Then the real host and the fake give the same sequence of journaled events, with a "host_state" at every state change of the turn

  @id:antigravity-attach
  Scenario: Attaching to the Antigravity host
    Given a freshly started Antigravity host, real or fake, with the fake agy as its native
    When a client attaches
    Then the fake host announces the same capabilities as the real host
    And the real host and the fake give the same journaled events up to the attach

  @id:antigravity-turn
  Scenario: A whole turn on the Antigravity host
    Given an Antigravity host, real or fake, with a client attached and the fake agy as its native
    When a turn is offered and agy answers with one text message and ends the prompt
    Then the real host and the fake give the same sequence of journaled events

  @id:drift-fails
  Scenario: A real host that changes and a fake that does not
    Given the recorded sequence of the real host with one more "host_state" than the fake's at position 3
    When the contract compares them
    Then it fails naming position 3, the real host's event and the fake's event

  @id:contract-runs-on-every-change
  Scenario: The contract runs in the whole repository's suite
    Given the test targets that run the contract on the real and the fake Claude host, the real and the fake Codex host, and the real and the fake Antigravity host
    When "bazelisk test //..." is planned
    Then all six are part of it and none carries the tag "manual"

  @id:tests-use-the-faithful-fakes
  Scenario: The orchestrator's and the daemon's tests use the fakes that pass the contract
    Given the fake Claude, Codex and Antigravity hosts the orchestrator's and the daemon's tests start
    When the contract runs
    Then every one of them is a fake host the contract checks, the Claude host of the orchestrator's batches and the one of the daemon's tasks included, with none left unchecked

  @id:claude-batch-through-the-store
  Scenario: An orchestrator batch on the fake Claude host is recorded by the store
    Given the orchestrator on the fake Claude host and the SQLite store
    When a batch of two requests runs to its report
    Then the store records each batch report at the cursor of its event, past the "host_state" events in between
    And the run's last recorded cursor is the cursor of the last report

  @id:codex-batch-through-the-store
  Scenario: An orchestrator batch on the fake Codex host is recorded by the store
    Given the orchestrator on the fake Codex host and the SQLite store
    When a batch of two requests runs to its report
    Then the store records each batch report at the cursor of its event, past the "host_state" events in between
    And the run's last recorded cursor is the cursor of the last report

  @id:no-case-lost
  Scenario: The cases of the removed real-host tests still run
    Given the tests that "//crates/engine-sdk:engine_sdk_host_test" and "//crates/alondrad:codex_adoption_process_test" ran on December 8, 2026
    When the targets of "bazelisk test //..." are listed
    Then each of those cases runs in one of them on a fake host, by the same test name or a name listed beside it
