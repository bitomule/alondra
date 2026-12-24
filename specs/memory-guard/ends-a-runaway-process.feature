@spec:memory-guard.ends-a-runaway-process
Feature: A call of a node that outgrows the Mac's memory is ended and its node goes on
  A process a node's call started that holds more than a third of the Mac's memory is asked to end
  and, if it is still there on a later sample, killed. Its node is told and goes on working: one
  runaway process is cut, never the node, so the rule that memory never stops a node holds. Only the
  calls count: never the node's host, its session or its MCP servers, nor a program no node started.
  The first week after the daemon first looks it only notes what it would have ended.

  @id:ends-a-runaway-process @unit
  Scenario: A call past a third of the memory is ended once the week of noting is over
    Given a node whose call holds more than a third of the Mac's memory
    When the guard looks during the first week
    Then it ends nothing and notes the process once

  @id:ends-a-runaway-process-2 @unit
  Scenario: A call past a third of the memory is ended once the week of noting is over (2)
    Given a node whose call holds more than a third of the Mac's memory
    And the guard looks during the first week
    And it ends nothing and notes the process once
    When the guard looks after that week
    Then it asks the process to end and tells the node
    And a later look kills the process if it is still there

  @id:leaves-the-rest-alone @unit
  Scenario: Calls under a third and processes that are not calls are left alone
    Given a node whose calls hold exactly a third of the Mac's memory
    And its host, its MCP server and another program hold more than a third
    When the guard looks after the week of noting
    Then it ends nothing
