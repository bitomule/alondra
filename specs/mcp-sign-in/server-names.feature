@spec:mcp-sign-in.server-names
@decision:node-reports-failing-calls
Feature: A node names the MCP server it waits for as Claude Code lists it
  A node waits for an MCP server by the name Claude Code gives it: a server of the user's
  configuration ("linear") or a claude.ai connector ("claude.ai Linear"). Claude lists its servers
  when the node's session starts, before the claude.ai connectors have connected, so a connector
  can be missing from that first list. When a node waits for a server Alondra has not heard of,
  Alondra asks the node's Claude for its servers once and looks again before it refuses. A node may
  also name a server as its tools are named (mcp__claude_ai_Linear__*): that name stands for the
  server Claude lists. Claude Code leaves a claude.ai connector out of its list when a server of
  the user's configuration reaches the same address, so a refusal lists the servers Claude has and
  says so.

  @id:connector-listed-late @unit
  Scenario: A connector Claude listed after the node started is found by asking Claude again
    Given the node of task "t-1" reported the servers "linear" and "tracker" when its session started
    And its Claude now also has the claude.ai connector "claude.ai Linear", which needs a sign-in
    When the node waits for "claude.ai Linear"
    Then Alondra asks the node's Claude for its MCP servers once
    And task "t-1" waits for "claude.ai Linear" on the card of that server

  @id:tool-name-stands-for-server @unit
  Scenario: The name in a server's tools stands for the server Claude lists
    Given the node of task "t-1" reported the claude.ai connector "claude.ai Linear", which needs a sign-in
    When the node waits for "claude_ai_Linear"
    Then task "t-1" waits for "claude.ai Linear"

  @id:unknown-server-lists-what-claude-has @unit
  Scenario: A server Claude does not have is refused with the servers it has
    Given the node of task "t-1" reported the servers "linear" and "tracker"
    And its Claude still lists only those when Alondra asks again
    When the node waits for "claude.ai Tracker"
    Then the wait is refused with code "not_found" and the message "Claude has no MCP server named claude.ai Tracker. Its servers: linear, tracker. Claude Code leaves out a claude.ai connector when a server of its own configuration reaches the same address: wait for that one."
    And Alondra asked the node's Claude for its MCP servers once
    And task "t-1" goes on working

  @id:read-waits-bounded @unit
  Scenario: Asking Claude again waits at most 10 seconds
    Given the node of task "t-1" reported only the server "linear"
    And its Claude does not answer when Alondra asks for its MCP servers
    When the node waits for "claude.ai Linear"
    Then the wait is refused with code "not_found" within 10 seconds of the request
