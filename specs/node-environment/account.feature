@spec:node-environment.account @bazel
Feature: A node keeps the account Alondra selected for it
  A node starts with a small environment that already carries the account Alondra selected for it.
  On top of it come the variables its MCP servers name, in the user's or the repository's
  configuration, and the ones the user lists in "node_environment", each with the value the daemon
  has. Those variables only add: a value the node already has stays, and the variables that pick or
  sign in an account of the node's own provider are never taken from them. Another provider's
  variables do reach the node, because an MCP server may need them and they do not change its
  account.

  @id:selected-account-stays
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

  @id:own-sign-in-never-added
  Scenario Outline: A variable that would sign the node in is not added
    Given a <provider> node whose environment lacks <variables>
    And a daemon that has a value for each of them
    When its "node_environment" names them
    Then the node's environment still lacks each of them

    Examples:
      | provider    | variables                                                                                                                                                              |
      | Claude      | "CLAUDE_CONFIG_DIR", "CLAUDE_HOME", "CLAUDE_SECURESTORAGE_CONFIG_DIR", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN" and "CLAUDE_CODE_OAUTH_TOKEN"                       |
      | Codex       | "CODEX_HOME", "OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "OPENAI_FEDERATION_RULE_ID", "OPENAI_IDENTITY_TOKEN_FILE" and "OPENAI_WORKLOAD_IDENTITY_CONTEXT" |
      | Antigravity | "GEMINI_HOME", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_APPLICATION_CREDENTIALS" and "GOOGLE_CLOUD_PROJECT"                                                          |

  @id:existing-value-stays
  Scenario: A variable the node already has keeps its value and a missing one is added
    Given a Claude node whose environment holds "PATH" as "/usr/bin" and lacks "FIRECRAWL_API_KEY"
    And a daemon that has another "PATH" and a "FIRECRAWL_API_KEY"
    When the repository's ".mcp.json" names both
    Then the node's "PATH" is "/usr/bin" and its "FIRECRAWL_API_KEY" is the daemon's

  @id:other-providers-reach-the-node
  Scenario Outline: Another provider's variables reach the node
    Given a <provider> node and a daemon that has a value for <variables>
    When its "node_environment" names them
    Then the node's environment holds each of them with the daemon's value

    Examples:
      | provider    | variables                                |
      | Claude      | "OPENAI_API_KEY" and "GEMINI_API_KEY"    |
      | Codex       | "CLAUDE_CONFIG_DIR" and "GEMINI_API_KEY" |
      | Antigravity | "OPENAI_API_KEY" and "CODEX_HOME"        |

  Scenario Outline: A node on an added Claude account names its folder by a path Claude Code protects
    Rests on: an-added-account-is-named-by-a-protected-path
    Given a Claude account "work" the user added, whose folder in Alondra's home <holds>
    When a node starts on it
    Then its "CLAUDE_CONFIG_DIR" and "CLAUDE_HOME" hold "accounts/work/.claude" of Alondra's home, a link to "accounts/work"
    And its "CLAUDE_SECURESTORAGE_CONFIG_DIR" holds "accounts/work" of Alondra's home, the folder its sign-in is kept under

    Examples:
      | holds                                             |
      | has no ".claude", as an earlier version left it   |
      | already has the link a node before it started with |

  Scenario: An account folder with a ".claude" of its own is named as it is
    Given a Claude account "work" the user added, whose folder holds a ".claude" folder with files
    When a node starts on it
    Then its "CLAUDE_CONFIG_DIR" and "CLAUDE_HOME" hold "accounts/work" of Alondra's home
    And that ".claude" folder keeps its files

  Scenario: A node on the default Claude account names no folder
    Given a Claude node on the default account, which is the user's own profile
    When it starts
    Then its environment holds exactly the variables the daemon's configuration gives every Claude node
