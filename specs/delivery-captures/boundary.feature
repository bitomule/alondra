@spec:delivery-captures.boundary
@decision:component-boundaries
Feature: What the check of a delivery's captures may reach
  The check compares the images a pull request's description shows with the files the
  delivery attaches. It reads the description once, when the delivery arrives, and never
  again: what the card shows afterwards comes from the delivery's own attachments. It
  depends on no other component with specs.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The check depends on no other component
    Given the boundary of "delivery-captures"
    When the components it depends on are listed
    Then the list is empty
