@spec:node-environment.account
Feature: A node keeps the account Alondra selected for it
  A node starts with a small environment that already carries the account Alondra selected for it.
  On top of it come the variables its MCP servers name, in the user's or the repository's
  configuration, and the ones the user lists in "node_environment", each with the value the daemon
  has. Those variables only add: a value the node already has stays, and the variables that pick or
  sign in an account of the node's own provider are never taken from them. Another provider's
  variables do reach the node, because an MCP server may need them and they do not change its
  account.

  @id:selected-account-stays @unit
  Scenario Outline: A configuration that names the account's variable does not move the node to another account
    Given a <provider> node whose environment holds "<variable>" with the value of the selected account
    And a daemon whose own "<variable>" holds another value
    When its MCP configuration or "node_environment" names "<variable>"
    Then the node's "<variable>" holds the value of the selected account

    Examples:
      | provider    | variable          |
      | Claude      | CLAUDE_CONFIG_DIR |
      | Codex       | CODEX_HOME        |
      | Antigravity | GEMINI_API_KEY    |

  @id:own-sign-in-never-added @unit
  Scenario Outline: A variable that would sign the node in is not added
    Given a <provider> node whose environment lacks <variables>
    And a daemon that has a value for each of them
    When its "node_environment" names them
    Then the node's environment still lacks each of them

    Examples:
      | provider    | variables                                                                                                                                                              |
      | Claude      | "CLAUDE_CONFIG_DIR", "CLAUDE_HOME", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN" and "CLAUDE_CODE_OAUTH_TOKEN"                                                          |
      | Codex       | "CODEX_HOME", "OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "OPENAI_FEDERATION_RULE_ID", "OPENAI_IDENTITY_TOKEN_FILE" and "OPENAI_WORKLOAD_IDENTITY_CONTEXT" |
      | Antigravity | "GEMINI_HOME", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_APPLICATION_CREDENTIALS" and "GOOGLE_CLOUD_PROJECT"                                                          |

  @id:existing-value-stays @unit
  Scenario: A variable the node already has keeps its value and a missing one is added
    Given a Claude node whose environment holds "PATH" as "/usr/bin" and lacks "FIRECRAWL_API_KEY"
    And a daemon that has another "PATH" and a "FIRECRAWL_API_KEY"
    When the repository's ".mcp.json" names both
    Then the node's "PATH" is "/usr/bin" and its "FIRECRAWL_API_KEY" is the daemon's

  @id:other-providers-reach-the-node @unit
  Scenario Outline: Another provider's variables reach the node
    Given a <provider> node and a daemon that has a value for <variables>
    When its "node_environment" names them
    Then the node's environment holds each of them with the daemon's value

    Examples:
      | provider    | variables                                |
      | Claude      | "OPENAI_API_KEY" and "GEMINI_API_KEY"    |
      | Codex       | "CLAUDE_CONFIG_DIR" and "GEMINI_API_KEY" |
      | Antigravity | "OPENAI_API_KEY" and "CODEX_HOME"        |
