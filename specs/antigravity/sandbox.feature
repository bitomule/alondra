@spec:antigravity-sandbox.sandbox
@decision:antigravity-nodes-run-in-agys-sandbox
Feature: A node's agy runs in its sandbox and asks only to leave it
  A node's agy always runs in agy's own sandbox, which confines the commands
  it runs. The host never starts agy with "--dangerously-skip-permissions": on
  a real agy that flag runs a command the model marks "BypassSandbox" outside
  the sandbox without asking anyone. Instead of asking the user for
  everything, the host answers by itself every request the sandbox already
  confines: a command that stays in the sandbox, a file tool that touches only
  the working folder, and Alondra's own tools, which agy calls through its own
  tool "call_mcp_tool" naming the server "alondra". What is left is leaving
  the sandbox (a command marked "BypassSandbox", a file outside the working
  folder, or any other tool), which reaches the user as a permission in
  Alondra's default mode and is denied without a card in "dontAsk". Plan mode
  asks for everything, as before.

  @id:agy-starts-in-its-sandbox @unit
  Scenario Outline: agy always starts in its sandbox and never skips permissions
    Given a node in the mode "<mode>" on <account>
    When the host opens its session
    Then agy starts with the arguments <arguments>
    And no argument is "--dangerously-skip-permissions"

    Examples:
      | mode    | account                                                                                           | arguments                                                                                      |
      | default | the default Google account                                                                        | "acp" and "--sandbox"                                                                          |
      | plan    | the default Google account                                                                        | "acp" and "--sandbox"                                                                          |
      | dontAsk | the named account "work" whose folder is "/Users/ana/.alondra/provider-accounts/antigravity/work" | "acp", "--gemini-dir", "/Users/ana/.alondra/provider-accounts/antigravity/work" and "--sandbox" |

  @id:default-mode-is-accept-edits @unit
  Scenario Outline: Alondra's modes map to agy's modes
    Given an agy that offers the modes "default", "accept-edits" and "plan"
    When a node opens in the mode "<alondra>"
    Then agy receives "session/set_mode" "<agy>"
    And an agy that offers no "accept-edits" mode is left in "default" for the modes "default" and "dontAsk"

    Examples:
      | alondra | agy          |
      | default | accept-edits |
      | dontAsk | accept-edits |
      | plan    | plan         |

  @id:sandboxed-command-runs-without-a-card @unit
  Scenario: A command that stays in the sandbox runs without a card
    Given a node in Alondra's default mode
    When agy asks permission for the tool call named "run_command" whose arguments have "BypassSandbox" false and "CommandLine" "make test", offering "Allow" (allow_once) and "Deny" (reject_once)
    Then the host answers it with the "allow" option and no decision is reported
    And the same request with "BypassSandbox" true is reported as a decision
    And the same request without a "BypassSandbox" argument, or with one that is not a boolean, is reported as a decision

  @id:file-inside-the-worktree-runs-without-a-card @unit
  Scenario Outline: A file tool that touches only the worktree runs without a card
    Given a node in Alondra's default mode whose working folder is "/Users/ana/Projects/lumo-wt"
    When agy asks permission for a tool call of kind "<kind>" whose locations are <locations>
    Then the host <answer>

    Examples:
      | kind   | locations                                                                                 | answer                                                         |
      | edit   | "/Users/ana/Projects/lumo-wt/src/main.rs"                                                 | answers it with the "allow" option and no decision is reported |
      | read   | "/Users/ana/Projects/lumo-wt/README.md" and "/Users/ana/Projects/lumo-wt/src/lib.rs"      | answers it with the "allow" option and no decision is reported |
      | read   | "/Users/ana/Projects/lumo/.git/HEAD"                                                      | reports it as a decision                                       |
      | edit   | "/Users/ana/Projects/lumo-wt/src/main.rs" and "/Users/ana/.zshrc"                         | reports it as a decision                                       |
      | edit   | "/Users/ana/Projects/lumo-wt/../lumo/src/main.rs"                                         | reports it as a decision                                       |
      | edit   | "/Users/ana/Projects/lumo-wt/link/main.rs", where "link" is a link to "/Users/ana/Shared" | reports it as a decision                                       |
      | edit   | none                                                                                      | reports it as a decision                                       |
      | delete | "/Users/ana/Projects/lumo-wt-other/a.txt"                                                 | reports it as a decision                                       |
      | fetch  | none                                                                                      | reports it as a decision                                       |

  @id:own-tools-through-call-mcp-tool @unit
  Scenario: Alondra's tools, which agy calls through "call_mcp_tool", run without a card
    Given a node in Alondra's default mode
    When agy asks permission for the tool call named "call_mcp_tool" titled "MCP Tool present_result" whose arguments have "ServerName" "alondra", "ToolName" "present_result" and "Arguments" an object
    Then the host answers it with the "allow" option and no decision is reported
    And the same call with "ServerName" "alondra-other" or "postgres" is reported as a decision
    And a call titled "MCP Tool present_result" whose arguments name no server is reported as a decision

  @id:leaving-the-sandbox-asks-the-user @unit
  Scenario: Leaving the sandbox reaches the user as a permission with agy's command
    Given a node in Alondra's default mode
    When agy asks permission for the tool call "call_7" named "run_command" whose arguments have "BypassSandbox" true, "CommandLine" "gh pr create --fill" and "toolSummary" "Open the pull request", offering "Allow" (allow_once) and "Deny" (reject_once)
    Then it reports a decision of kind "permission" with the tool use id "call_7", the tool "run_command" and an input whose "command" is "gh pr create --fill" and whose "description" is "Open the pull request"
    And the card the user gets is titled "run_command: Open the pull request" and shows the command "gh pr create --fill" in a code block
    And allowing it selects "allow" and denying it selects "deny"

  @id:file-outside-asks-with-its-path @unit
  Scenario: A file tool outside the worktree reaches the user with its path
    Given a node in Alondra's default mode whose working folder is "/Users/ana/Projects/lumo-wt"
    When agy asks permission for the tool call named "write_file" of kind "edit" whose arguments have "Path" "/Users/ana/notes/todo.md"
    Then it reports a decision of kind "permission" with the tool "write_file" and an input whose "file_path" is "/Users/ana/notes/todo.md"
    And the card the user gets is titled "write_file: /Users/ana/notes/todo.md"

  @id:card-offers-what-alondra-can-keep @unit
  Scenario: An Antigravity command card offers allowing once, allowing in the task and denying, and never "allow always"
    Given an Antigravity permission for the command "git commit -m wip" that leaves the sandbox, in a task whose worktree is its working folder
    When its card is built
    Then its options are allowing once, allowing in this task and denying
    And it offers no "allow always", which would write a rule into agy's settings
    And a permission for a file outside the worktree offers allowing once and denying only

  @id:allowed-in-the-task-is-answered-by-the-host @unit
  Scenario: A command allowed in the task is answered by Alondra when it is asked again
    Given the user allowed in this task the command "git commit -m wip" that left the sandbox
    When agy asks again, in the same task, for "git commit -m wip" with "BypassSandbox" true
    Then Alondra answers it with the "allow" option and the user gets no card
    And a request for "git commit -m second" in the same task reaches the user as a card
    And a request for "git push --force" in the same task reaches the user as a card
    And in another task the same "git commit -m wip" request reaches the user as a card
    And nothing is written into agy's settings

  @id:dont-ask-denies-leaving-the-sandbox @unit
  Scenario: In dontAsk, leaving the sandbox is denied without a card
    Given a node in the mode "dontAsk"
    When agy asks permission for "run_command" with "BypassSandbox" false, then with "BypassSandbox" true, then for "call_mcp_tool" with "ServerName" "alondra" and "ToolName" "present_result"
    Then the first is answered "allow", the second "deny" and the third "allow", all without a decision

  @id:plan-mode-asks-everything @unit
  Scenario: In plan mode every request is asked, even one the sandbox confines
    Given a node in the mode "plan"
    When agy asks permission for "run_command" with "BypassSandbox" false
    Then it is reported as a decision
