@spec:node-veto.hook
@decision:the-node-veto-runs-in-the-host
Feature: The Claude host refuses before a tool runs
  The Agent SDK host checks every tool call of a Claude session before it runs, in its own process,
  for a task's agent, its subagents and the orchestrator alike. A refused call never runs and never
  becomes a decision for the user; the session reads the refusal text and goes on. A call the auto
  mode approves is checked too. If the check itself fails, the call goes on to the normal
  permission flow, as it did when the plugin's hook checked it.

  @id:auto-approved-refused @unit
  Scenario: A call the auto mode approves is refused before it runs
    Given a task's Claude session in auto mode
    When it runs Bash with the command "cat ~/Library/Containers/com.example.notes/data"
    Then the session receives a denial with the other apps' data refusal text
    And the host asks the daemon for no decision about that call

  @id:subagent-refused @unit
  Scenario: A subagent's call is refused the same way
    Given a task's Claude session whose subagent runs a tool
    When the subagent runs Bash with the command "alondra answer t-1 yes"
    Then the session receives a denial with the user commands refusal text

  @unit
  Scenario Outline: An agent of any host that runs the installed program writes nothing
    Given a session of <who> on the <harness> host whose PATH holds an "alondra" that writes a file when it runs
    When it runs the command "alondra spec run"
    Then the session receives a denial with the refusal text of the installed programs
    And that file does not exist

    Examples:
      | who              | harness     |
      | a task's agent   | Claude      |
      | a subagent       | Claude      |
      | the orchestrator | Claude      |
      | a task's agent   | Codex       |
      | a task's agent   | Antigravity |

  @id:orchestrator-refused @unit
  Scenario: The orchestrator's call is refused the same way
    Given the orchestrator's Claude session
    When it reads the file "/Users/ana/.alondra/tui-key.pem"
    Then the session receives a denial with the signing key refusal text

  @id:ordinary-call-goes-on @unit
  Scenario: An ordinary call goes on to the normal permission flow
    Given a task's Claude session
    When it runs Bash with the command "make test"
    Then the host returns no decision from the veto and the call reaches the permission flow

  @id:failed-check-goes-on @unit
  Scenario: A check that fails lets the call go on
    Given a task's Claude session whose veto check throws an error
    When it runs Bash with the command "make test"
    Then the call reaches the permission flow as if the veto had let it go on

  @id:no-self-wake-tools @unit
  Scenario: Claude sessions start without the tools that schedule their own wake
    Given a task's Claude session started with the disallowed tool "WebFetch" from its options
    And the orchestrator's Claude session
    When each session starts
    Then each starts with "CronCreate" and "ScheduleWakeup" among its disallowed tools
    And the task's session also keeps "WebFetch" among them
