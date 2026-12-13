@spec:node-veto.boundary
@decision:component-boundaries
Feature: What the node veto may reach
  The node veto decides from the tool a session is about to run and that tool's input alone. It
  reads no state of the daemon, the domain or the Mac, so the same call gets the same answer in a
  test, in the host and in the daemon.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The node veto depends on no other component
    Given the boundary of "node-veto"
    When the components it depends on are listed
    Then the list is empty
