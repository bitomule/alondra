@spec:antigravity.nodes
@decision:antigravity-blocked-tools-hold-the-account
Feature: Nodes run on Antigravity accounts
  A task node can run on an Antigravity account. Alondra starts the
  Antigravity host for it, the host starts the account's agy, and the node
  talks to agy over ACP: its instructions, the task's input, Alondra's own
  tools as an MCP server called "alondra", and the task's effort as the
  session's thinking level. The account's credentials reach only that agy.
  A node whose agy or host ends goes on in the same agy session with a new
  host, and a daemon that restarts takes over the host that still runs
  instead of starting a second agy. These scenarios run the daemon on the
  fake Antigravity host, which sends what the real host sends (the host
  contract of legacy.host-contract); what the real host does with agy is
  checked by the host's own tests, in the scenarios of antigravity.sessions
  and antigravity.key.

  @id:turn-through-host-and-agy
  Scenario: A node on the default Google account runs its turn through the host
    Given the default Antigravity account with access "google" and a task whose input is "Write the release notes through Antigravity" with effort "high"
    When the task's node is launched and its turn settles
    Then the task's provider is Antigravity and its node's driver is "antigravity-acp"
    And the host was started for the default account with access "google"
    And the host was given the node's instructions, the MCP server "alondra" and the thinking level "high"
    And the host was offered the input "Write the release notes through Antigravity" once
    And what the host answered, "Hello from Antigravity", is the node's answer in the task's context

  @id:key-reaches-only-its-agy
  Scenario: An API key account's key reaches the host only through the account's key file
    Given a named Antigravity account "studio" with access "api_key" and a key in its key file
    When the account's node is launched and stopped
    Then the host was started for "studio" with access "api_key" and the account's folder
    And nothing the daemon sent the host holds the key
    And no file under Alondra's home other than the key file holds the key

  @id:interrupt-cancels-the-prompt
  Scenario: Interrupting a node cancels its prompt and ends its turn
    Given a node on the default Antigravity account whose host is working on a turn
    When the user interrupts the node's turn
    Then the host received exactly one interrupt
    And the task is no longer working

  @id:force-stop-ends-host-and-agy
  Scenario: Stopping a node ends its host
    Given a node on the default Antigravity account whose host is working on a turn
    When the node is stopped
    Then the host was told to stop and has ended
    And the node holds no host afterwards

  @id:restarted-daemon-adopts-the-host
  Scenario: A restarted daemon takes over the running host
    Given a node on the default Antigravity account whose host is working on a turn
    When the daemon restarts and takes the node over
    Then it drives the same host, with no second host started
    And the host was offered the turn's input once: no input was sent again

  @id:dead-agy-resumes-the-session
  Scenario: A node whose host ended mid-turn goes on with a new host
    Given a node on the default Antigravity account whose host is working on a turn
    When the host ends and the node's ended host is replaced
    Then the new host is started for the same node and the same state folder, where the session the first host opened is kept
    And the node starts its next turn

  @id:removed-key-starts-no-later-agy
  Scenario: After a key is removed, no later host of the account runs a turn
    Given a node on the named "api_key" account "studio" whose host is working on a turn
    When the account's key is removed, the host ends and the node's ended host is replaced
    Then the new host is handed the turn's input and refuses it as signed out, as the real host does for an account without its key
    And the account's key file does not exist

  @id:task-moves-to-antigravity
  Scenario: A task moves to an Antigravity account whose catalog offers a model
    Given a task on a Codex account and a signed-in default Antigravity account whose model catalog offers a model
    When the task is moved to the Antigravity account
    Then the move is offered and the task is moving to the Antigravity account

  @id:key-change-recorded-against-the-current-state
  Scenario: A key change is recorded whatever committed since it was read
    Given a named "api_key" account "studio" without a key
    When the user's key change for "studio" arrives after another change of the domain committed
    Then the change is recorded: "studio" has a key and its credential generation is 1

  @id:no-orchestrator-batches
  Scenario: Antigravity is never asked for the orchestrator's batches
    Given the registry of the providers that run the orchestrator's batches, with a Codex provider added
    When the missing batch providers are listed
    Then Claude is listed and Antigravity is not

  @id:turn-cut-and-resumed
  Scenario: A turn cut by its host dying goes on in the same session with a new host
    Given a node on Antigravity whose host dies with exit 137 while its first turn runs
    When the daemon replaces the host
    Then the new host is offered "Check where you were" and reports the same session, resumed, in process generation "2"
    And after that turn ends without a result, the node is offered "Your turn ended without a result"
    And exactly two hosts started, and each played its transcript to the end
