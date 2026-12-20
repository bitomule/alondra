@spec:problem-cards.boundary
@decision:spec-engine/component-boundaries
Feature: What the problem cards may reach
  The cards that say a task stopped or cannot start only word what Alondra already knows.
  They start, stop and retry nothing themselves.

  @id:depends-on-no-component @unit
  Scenario: The problem cards depend on no other component
    Given the boundary of "problem-cards"
    When the components it depends on are listed
    Then the list is empty
