@spec:mcp-sign-in.woken-host
Feature: A node woken to sign in keeps its host until the browser comes back
  Connect on the card of a task that waits for an MCP server asks a node's Claude to open the
  sign-in. A node that rests with its host closed takes its host back for it. Claude then listens
  on loopback, inside that host's process, for the browser's return from the provider, and waits
  for it up to five minutes. Closing the host closes the listener, and the browser that comes back
  finds nothing on that port. So the host stays open while its Claude opens the sign-in and while
  it listens for the return, for at most six minutes, and its rest begins once the listener
  closed. What Claude answers to open the sign-in is read as it comes, before the node takes any
  input.

  @id:answer-read-before-input @unit
  Scenario: A host taken back to answer a control has its answer read before any input
    Given a node whose host closed while it rested
    And a host that resumes its session took the node back for a control "mcp_status"
    When Claude answers the control
    Then Alondra keeps the answer as the host's evidence without the node taking any input

  @id:opening-host-stays-open @unit
  Scenario: A node whose Claude is opening a sign-in holds its host
    Given Connect asked the node of task "t-1" to open the sign-in to "linear"
    When the hosts that rest are looked at
    Then the node of "t-1" is opening a sign-in and its host stays open
    And the next Connect for "linear" waits for that same sign-in
    And once a Connect saw the sign-in answered, nothing holds the node for it

  @id:listening-host-stays-open @unit
  Scenario: A resting host stays open while its Claude listens for the browser's return
    Given a resting node whose Claude listens on loopback for the return of a sign-in
    When it has rested 120 s, longer than a resting host stays open
    Then its host is still open and the listener is looked at again 2 s later
    And once the listener closed, its host closes after the usual rest

  @id:hold-ends-with-claude-wait @unit
  Scenario: No listener keeps a resting host open for more than six minutes
    Given a resting node whose port still has a listener six minutes after it was first seen
    When its rest is counted
    Then its rest begins at six minutes and its host closes after the usual rest
