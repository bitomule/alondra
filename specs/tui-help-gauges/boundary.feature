@spec:tui-help-gauges.boundary
@decision:component-boundaries
Feature: What the help's bars may reach
  The help draws the bars from the same status the header draws them from. It depends on no other
  component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The help's bars depend on no other component
    Given the boundary of "tui-help-gauges"
    When the components it depends on are listed
    Then the list is empty
