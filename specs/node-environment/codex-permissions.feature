@spec:node-environment.codex-permissions
Feature: A Codex node's commands leave the agent settings of its worktree as they are
  A Codex node runs its commands under a permission profile that Alondra sends with its
  conversation. They write in the worktree and nowhere else, without network. The files that
  configure the agents of that worktree, ".claude" and ".mcp.json", are read-only for them, as
  ".git", ".codex" and ".agents" already are in Codex's ":workspace" profile. A command that needs
  more asks for it, and Codex's automatic reviewer decides. A command the node hands to Alondra runs
  without the profile, as an approved one does, so the reviewer decides it before Alondra gets it. The
  orchestrator is not covered here: it keeps its own read-only session without commands.

  @id:worktree-profile @unit
  Scenario Outline: A Codex node's conversation opens with Alondra's profile
    Given a Codex node whose conversation <conversation>
    When its session opens
    Then "<request>" selects the permissions "alondra-worker" and carries no "sandbox"
    And its configuration defines "alondra-worker" as an extension of ":workspace" with the network off
    And that profile gives "read" to ".claude" and ".mcp.json" of the workspace, to ":tmpdir" and to ":slash_tmp"

    Examples:
      | conversation   | request       |
      | is new         | thread/start  |
      | already exists | thread/resume |

  @id:each-turn-names-its-profile @unit
  Scenario Outline: Each turn names the profile of the node's mode
    Given a Codex node in the mode "<mode>"
    When a turn starts
    Then "turn/start" selects the permissions "<permissions>" and carries no "sandboxPolicy"
    And its approval policy is "<approval>" and its reviewer is "<reviewer>"

    Examples:
      | mode    | permissions    | approval   | reviewer    |
      | default | alondra-worker | on-request | auto_review |
      | plan    | :read-only     | on-request | auto_review |
      | dontAsk | alondra-worker | never      | user        |

  @id:approved-plan-can-write @unit
  Scenario: The turn after an approved plan can write in the worktree again
    Given a Codex node that presented a plan in a turn with the permissions ":read-only"
    When the user approves the plan
    Then the next "turn/start" selects the permissions "alondra-worker"

  @id:managed-profiles @unit
  Scenario: An organization that lists the allowed profiles keeps the node on the sandbox settings
    Given a Codex whose managed requirements list allowed permission profiles without "alondra-worker"
    When a Codex node's session opens and a turn starts
    Then "thread/start" carries the sandbox "workspace-write" and no permissions
    And "turn/start" carries a "workspaceWrite" sandbox policy limited to the worktree, without network, and no permissions

  @unit
  Scenario Outline: The reviewer decides every command handed to Alondra
    Rests on: the-reviewer-decides-the-commands-handed-to-alondra
    Given a Codex node whose commands are held by <limits>
    When its session opens
    Then its configuration of the MCP server "alondra" gives "run_command" and "spec_run" the approval mode "prompt"
    And every other tool of that server keeps the approval mode "approve"

    Examples:
      | limits                                |
      | the permission profile alondra-worker |
      | the sandbox workspace-write           |

  @unit
  Scenario: The tools that hand a command to Alondra say it runs without the node's limits
    Given the tools of Alondra's MCP server for a node
    When their descriptions are read
    Then the ones of "run_command" and "spec_run" say "runs outside your sandbox, with network and the user's access to files"
