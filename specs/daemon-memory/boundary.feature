@spec:daemon-memory.boundary
@decision:component-boundaries
Feature: What the daemon's memory checks may reach
  The memory checks build a HOME of realistic size, open the daemon's domain on it and count the
  bytes it keeps allocated. They read the domain through its own store and rules, never a private
  copy of them, so what they measure is what the daemon holds.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The memory checks depend on no other component
    Given the boundary of "daemon-memory"
    When the components it depends on are listed
    Then the list is empty
