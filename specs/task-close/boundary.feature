@spec:task-close.boundary
@decision:spec-engine/component-boundaries @bazel
Feature: What the close rules may reach
  The domain rules that decide when a task ends and which worktrees it still holds decide on
  the domain's state alone. Only the engine side of the component (the closer and the
  worktree code) runs git and touches the disk, so the same commands give the same state in a
  test, in the daemon and on a replay.

  @id:rules-reach-nothing-outside
  Scenario: The domain files of the component never reach the disk, the network, a program or a thread
    Given the files the component "task-close" owns under "crates/domain-rules" and "crates/domain-model"
    When they are searched for "std::fs", "std::process", "std::net", "std::thread", "std::env", "SystemTime", "Instant", "now_millis" and "random"
    Then none of them is used
