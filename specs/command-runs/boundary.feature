@spec:command-runs.boundary
@decision:component-boundaries
Feature: What running a node's commands may reach
  This component runs the commands a node hands to Alondra in the task's worktree, keeps them
  while they run and gives their outcome to the task flow, which wakes the node.

  @id:depends-only-on-task-flow @boundary:dependencies
  Scenario: The only component command runs depend on is the task flow
    Given the boundary of "command-runs"
    When the components it depends on are listed
    Then they are exactly "task-flow"
