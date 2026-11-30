@spec:sdd-record.boundary
@decision:component-boundaries
Feature: What the record of spec-driven work may reach
  The record keeps, for every ended task, what its specs, stages, models, cost and outcome were,
  and answers the comparisons asked of it. It takes no part in running a task, except the trial
  that picks the implementer's model for the tasks in it.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The record of spec-driven work depends on no other component
    Given the boundary of "sdd-record"
    When the components it depends on are listed
    Then the list is empty
