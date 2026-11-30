@spec:tui-commands.boundary
@decision:component-boundaries
Feature: What the TUI's command line may reach
  The command line turns what the user types after «:» into a screen to open. It depends on no
  other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The command line depends on no other component
    Given the boundary of "tui-commands"
    When the components it depends on are listed
    Then the list is empty
