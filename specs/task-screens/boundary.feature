@spec:task-screens.boundary
@decision:component-boundaries
Feature: What the task screens may reach
  The task screens are the list of tasks, the header's counts and the detail of one task, built
  once for every client from the domain's state and what the daemon reads live. They depend on no
  other component with specs, so the same state draws the same screens in a test and in the daemon.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The task screens depend on no other component
    Given the boundary of "task-screens"
    When the components it depends on are listed
    Then the list is empty
