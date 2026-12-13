@spec:usage-hold.boundary
@decision:component-boundaries
Feature: What the usage hold may reach
  The usage hold decides when a task that its account's usage limit holds goes on, for every
  provider with a usage meter, and whether it goes on on another account of the same provider. It
  reads the domain's state, the usage readings the daemon already recorded and the time of each
  conversation's last request; it measures nothing itself, and it chooses another account only
  through the distribution between accounts the user configured.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The usage hold depends on no other component
    Given the boundary of "usage-hold"
    When the components it depends on are listed
    Then the list is empty
