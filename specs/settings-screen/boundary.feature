@spec:settings-screen.boundary
@decision:component-boundaries
Feature: What the Settings screen may reach
  The Settings screen of the terminal and its model rows show what the Mac's views say. They
  depend on no other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The Settings screen depends on no other component
    Given the boundary of "settings-screen"
    When the components it depends on are listed
    Then the list is empty
