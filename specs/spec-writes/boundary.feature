@spec:spec-writes.boundary
@decision:component-boundaries
Feature: What the spec writer may reach
  Alondra's spec writer puts the spec files the user approved into a task's worktree, and holds
  the messages for the task's agent until it did. It decides with the rules of the task flow on
  the domain's state and writes through the domain's worktree port.

  @id:depends-only-on-task-flow @boundary:dependencies
  Scenario: The only component the spec writer depends on is the task flow
    Given the boundary of "spec-writes"
    When the components it depends on are listed
    Then they are exactly "task-flow"
