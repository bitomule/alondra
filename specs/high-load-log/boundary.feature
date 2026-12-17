@spec:high-load-log.boundary
@decision:component-boundaries
Feature: What the high-load log may reach
  The log reads the samples of the Mac and the names of its programs through the processes port.
  It never keeps a program's arguments.

  @id:depends-on-no-component @boundary:dependencies @judged
  Scenario: The high-load log depends on no other component
    Given the boundary of "high-load-log"
    When the components it depends on are listed
    Then the list is empty
