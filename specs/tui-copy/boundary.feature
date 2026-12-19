@spec:tui-copy.boundary
@decision:component-boundaries
Feature: What selecting and copying in the TUI may reach
  Selecting text with the mouse, the copy keys, the reader layout and the audited card screens
  decide from what the TUI has on screen. They depend on no other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: Copying depends on no other component
    Given the boundary of "tui-copy"
    When the components it depends on are listed
    Then the list is empty
