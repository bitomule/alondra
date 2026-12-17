@spec:rollback.boundary
@decision:component-boundaries
Feature: What the rollback command may reach
  The rollback reads the install links, the release cache and the system's signing and service
  tools. It depends on no other component with specs, and never on the daemon or a task.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The rollback depends on no other component
    Given the boundary of "rollback"
    When the components it depends on are listed
    Then the list is empty
