@spec:node-veto.refusals
@decision:the-node-veto-runs-in-the-host
Feature: What a node may never run
  A node, its subagents and the orchestrator share the user's account on the Mac. A few tool calls
  are refused to them whatever an allow rule or the permission mode says: acting as the user through
  the CLI, writing to Alondra's databases with sqlite3, touching the user's signing key, reading
  other apps' data and walking the whole disk or home folder. Each refusal says what to do instead.
  The host and the daemon answer every call the same way, because both read the same list of cases.

  @id:user-commands @unit
  Scenario: The CLI commands that act as the user are refused
    Given a Bash call with the command "alondra --no-input answer t-1 yes"
    When the node veto checks it
    Then it is refused with "Nodes cannot run `alondra answer`, `send`, `device` or `orchestrator`: they act as the user. Use your Alondra MCP tools (ask, present_result) instead."

  @id:writable-database @unit
  Scenario: sqlite3 without read-only mode on Alondra's databases is refused
    Given a Bash call with the command "sqlite3 ~/.alondra/domain.db 'delete from tasks'"
    When the node veto checks it
    Then it is refused with "Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with."

  @id:read-only-database @unit
  Scenario: sqlite3 in read-only mode on Alondra's databases runs
    Given a Bash call with the command "sqlite3 -readonly ~/.alondra/domain.db .tables"
    When the node veto checks it
    Then it lets the call go on

  @id:signing-key @unit
  Scenario: The user's signing key is refused to every tool
    Given a Read call of the file "/Users/ana/.alondra/tui-key.pem"
    And a Bash call with the command "cat ~/.alondra/tui-key.pem"
    When the node veto checks each
    Then each is refused with "Nodes cannot touch the user's signing key."

  @id:app-data @unit
  Scenario: Other apps' data is refused
    Given a Bash call with the command "ls ~/Library/Containers/com.example.notes"
    And a Read call of the file "/Users/ana/Library/Group Containers/group.example/data.db"
    When the node veto checks each
    Then each is refused with "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time."

  @id:disk-walk @unit
  Scenario: Walking the whole disk or home folder is refused
    Given a Bash call with the command "find ~ -name '*.xcodeproj'"
    And a Grep call whose path is "/"
    When the node veto checks each
    Then each is refused with "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`."

  @id:monitor-like-bash @unit
  Scenario: A command run with Monitor is checked like a Bash command
    Given a Monitor call with the command "find / -name alondrad.log"
    When the node veto checks it
    Then it is refused with the same text as the disk walk

  @id:ordinary-calls @unit
  Scenario: Ordinary work runs
    Given a Bash call with the command "make test"
    And a Bash call with the command "find . -name '*.rs'"
    And a Read call of the file "/Users/ana/Projects/app/README.md"
    When the node veto checks each
    Then it lets each call go on

  @id:same-answers @unit
  Scenario: The host and the daemon give the same answer to every case
    Given the shared list of cases, each a tool, its input and the refusal text it expects or none
    When the host's veto and the daemon's veto check every case
    Then both answer exactly the refusal text each case names, and let the same cases go on
