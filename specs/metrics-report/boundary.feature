@spec:metrics-report.boundary
@decision:component-boundaries
Feature: What the metrics report may reach
  The metrics report puts the figures it is given into the words a person reads. The screens of
  every client and the command `alondra metrics` use the same words.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The metrics report depends on no other component
    Given the boundary of "metrics-report"
    When the components it depends on are listed
    Then the list is empty
