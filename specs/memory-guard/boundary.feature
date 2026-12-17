@spec:memory-guard.boundary
@decision:component-boundaries
Feature: What the memory guard may reach
  The memory guard decides from the process table and the bytes each process holds, both read
  through the Mac's processes port, and from which processes are under a node's host. It never
  reads the text a process prints.

  @id:depends-on-no-component @boundary:dependencies @judged
  Scenario: The memory guard depends on no other component
    Given the boundary of "memory-guard"
    When the components it depends on are listed
    Then the list is empty
