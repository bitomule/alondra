@spec:task-close.boundary
@decision:component-boundaries
Feature: What the close rules may reach
  The domain rules that decide when a task ends and which worktrees it still holds decide on
  the domain's state alone. Only the engine side of the component (the closer and the
  worktree code) runs git and touches the disk, so the same commands give the same state in a
  test, in the daemon and on a replay.

  @id:rules-reach-nothing-outside @boundary:dependencies
  Scenario: The domain files of the component never reach the disk, the network, a program or a thread
    Given the files the component "task-close" owns under "crates/domain-rules" and "crates/domain-model"
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The component depends only on session-recovery
    Given the boundary of "task-close"
    When the components it depends on are listed
    Then the list is "session-recovery"
