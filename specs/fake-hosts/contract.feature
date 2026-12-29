@spec:fake-hosts.contract
@decision:fake-hosts-pass-the-real-hosts-contract
Feature: The fake agent hosts send what the real ones send
  The daemon and the orchestrator talk to an agent host (Claude's, Codex's or Antigravity's) over the
  host protocol, and most tests replace the host with a fake written in Rust. A fake that drifts from
  the real host hides bugs: the real host once started sending "host_state" at every state change of a
  turn, the fakes never did, and the orchestrator's batches failed in production while every test
  passed. One contract pins what a host announces and the journaled events it sends on attach and over
  a whole turn, and the same contract runs against the real host and against its fake. The real host
  runs as it ships, with a scripted stand-in for the native agent: no account, no network, no daemon.
  Two sequences are the same when they hold the same events in the same order, with the same cursors,
  types and state fields. Ids, times and text bodies are not compared.

  @unit
  Scenario Outline: A host that reports its state does it from the attach
    Given a freshly started <host> host, real or fake
    When a client attaches
    Then the host announces the capability "host_state"
    And its first journaled event, at cursor 1, is "host_state" with the native unstarted and no open turn

    Examples:
      | host   |
      | Claude |
      | Codex  |

  @unit
  Scenario: The Antigravity host journals nothing before its session opens
    Given a freshly started Antigravity host, real or fake, with the fake agy as its native
    When a client attaches and offers the first input
    Then the real host and the fake announce the same capabilities, "host_state" not among them
    And the first journaled event of both, at cursor 1, is "alondra/sessionReady"

  @unit
  Scenario: A whole turn on the Claude host
    Given a Claude host, real or fake, with a client attached
    When a turn is offered and the native answers with one text message and a result
    Then the journaled events from cursor 2 start with "host_state" with the native running and no open turn, then "host_state" with the turn open and the input offered
    And after the result comes a "host_state" with no open turn
    And the real host, the fake of the orchestrator's batches and the fake of the daemon's tasks each send the sequence the contract pins for their turn

  @unit
  Scenario: A whole turn on the Codex host
    Given a Codex host, real or fake, with a client attached
    When a turn is offered and the native answers with one text message and ends it
    Then the real host and the fake both send the sequence the contract pins, with a "host_state" when the input is offered, when the turn opens and when it ends

  @unit
  Scenario: A whole turn on the Antigravity host
    Given an Antigravity host, real or fake, with a client attached and the fake agy as its native
    When a turn is offered and agy answers with one text message and ends the prompt
    Then the real host and the fake both send the sequence the contract pins, from "alondra/sessionReady" to "alondra/promptEnded" and the host's exit

  @unit
  Scenario: A fake that drifts from its real host fails the contract
    Given a sequence of the real host with one more "host_state" than the fake's, at position 3
    When the contract compares them
    Then it fails naming position 3, the real host's event and the fake's event

  @unit
  Scenario: The contract runs on every change
    Given the test targets that run the contract on the real and the fake host of Claude, Codex and Antigravity
    When the targets of "bazelisk test //..." are listed
    Then all six are among them and none carries the tag "manual"

  @unit
  Scenario: Every fake host the tests start is one the contract checks
    Given the fakes that play a Claude, Codex or Antigravity host in the orchestrator's and the daemon's tests
    When they are compared with the fakes the contract runs on
    Then every one of them is a fake the contract checks, the Claude host of the orchestrator's batches and the one of the daemon's tasks included

  @unit
  Scenario Outline: An orchestrator batch is recorded by the real store
    Given the orchestrator on the fake <host> host and the SQLite store
    When a batch of two requests runs to its end
    Then the store records each report of the batch at the cursor of its event, with gaps where the host sent "host_state"
    And the last recorded cursor is the one of the report that the host's process exited

    Examples:
      | host   |
      | Claude |
      | Codex  |
