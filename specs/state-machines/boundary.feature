@spec:state-machines.boundary
@decision:component-boundaries
Feature: What the state machines review may reach
  "state-machines" owns the two documents that describe and review every state machine of the
  service: what each state means, how it changes and what survives a restart. It runs no code:
  the sources it reviews are its inputs, so a change to any of them asks for the review again.

  @id:depends-on-no-component @boundary:dependencies @judged
  Scenario: The review depends on no other component
    Given the boundary of "state-machines"
    When the components it depends on are listed
    Then the list is empty
