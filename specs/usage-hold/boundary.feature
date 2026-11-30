@spec:usage-hold.boundary
@decision:component-boundaries
Feature: What the usage hold may reach
  The usage hold decides when a task that its account's usage limit holds goes on, for every
  provider with a usage meter. It reads the domain's state and the usage readings the daemon
  already recorded; it measures nothing itself and chooses no account.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The usage hold depends on no other component
    Given the boundary of "usage-hold"
    When the components it depends on are listed
    Then the list is empty
