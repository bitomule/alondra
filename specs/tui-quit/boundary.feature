@spec:tui-quit.boundary
@decision:component-boundaries
Feature: What the TUI's way out may reach
  The rule of what q does decides from what the TUI has on screen. It depends on no other
  component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The way out depends on no other component
    Given the boundary of "tui-quit"
    When the components it depends on are listed
    Then the list is empty
