@spec:edit-notice.providers
@decision:the-daemon-tells-an-agent-the-rules-once
@decision:antigravity-keeps-the-users-own-folder-untouched
Feature: How the notice reaches each provider
  Claude and Codex accept text next to the outcome of a tool call, so the agent reads the notice in
  the same step as the outcome of its change. Antigravity does not: there the notice comes just
  before the model's next step, through a hook in the folder Alondra keeps for the account. The
  account of the system uses the user's own folder, which Alondra never changes, so there the notice
  comes with the next message the agent gets. The orchestrator gets none.

  @id:with-the-outcome @unit
  Scenario Outline: Claude and Codex get it with the outcome of the change
    Given a <provider> task whose agent got no notice
    When its agent changes "src/refunds.rs" with <way>
    Then the host answers that call's hook with the notice of "refunds" as added context

    Examples:
      | provider | way             |
      | Claude   | its edit tool   |
      | Claude   | a shell command |
      | Codex    | its patch tool  |
      | Codex    | a shell command |

  @id:antigravity-next-step @unit
  Scenario Outline: Antigravity gets it before its next step
    Given an Antigravity task on an account whose folder Alondra keeps
    When its agent changes "src/refunds.rs" with <way> and goes on with two more steps of the same turn
    Then the notice of "refunds" is added before the first of the two steps, and only there

    Examples:
      | way             |
      | its edit tool   |
      | a shell command |

  @id:antigravity-system-account @unit
  Scenario: Antigravity on the system's account gets it with the next message
    Given an Antigravity task on the account of the system whose agent changed "src/refunds.rs"
    When its turn ends and Alondra hands it the next message
    Then that message starts with the notice of "refunds"
    And every file of the user's own Antigravity folder is as it was before the task

  @id:antigravity-hooks-kept @unit
  Scenario: Hooks already in the account's folder are kept
    Given an account folder Alondra keeps whose hooks file already has another hook
    When two Antigravity tasks start on that account
    Then the hooks file holds that hook as it was and Alondra's hook once

  @id:orchestrator @unit
  Scenario Outline: The orchestrator gets no notice
    When the orchestrator's session starts on <provider>
    Then the only hooks of its session are the ones it had before the notice existed

    Examples:
      | provider |
      | Claude   |
      | Codex    |
