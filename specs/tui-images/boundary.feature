@spec:tui-images.boundary
@decision:component-boundaries
Feature: What the TUI's image drawing may reach
  The piece that fetches, keeps and draws images in the TUI reads the stored files through the
  daemon's file route and the terminal it runs in. It depends on no other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: Image drawing depends on no other component
    Given the boundary of "tui-images"
    When the components it depends on are listed
    Then the list is empty
