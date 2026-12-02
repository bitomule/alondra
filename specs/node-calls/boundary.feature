@spec:node-calls.boundary
@decision:component-boundaries
Feature: What the handling of a node's calls may reach
  This component answers the calls a node's MCP server sends to Alondra, and keeps that server's
  side of them: how long it waits, when it sends a call again and what it tells the agent. It
  reads a task's commits for a validation only through the task flow.

  @id:depends-only-on-task-flow @boundary:dependencies
  Scenario: The only component the calls depend on is the task flow
    Given the boundary of "node-calls"
    When the components it depends on are listed
    Then they are exactly "task-flow"
