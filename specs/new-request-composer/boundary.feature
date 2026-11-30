@spec:new-request-composer.boundary
@decision:component-boundaries
Feature: What the TUI's new request composer may reach
  The composer draws the fields the daemon's form sends and keeps what the user picks until it is
  sent. It depends on no other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The composer depends on no other component
    Given the boundary of "new-request-composer"
    When the components it depends on are listed
    Then the list is empty
