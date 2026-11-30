@spec:task-specs-screen.boundary
Feature: What the screens of a task's specs may reach
  The screens of a task's specs are drawn from the domain's state alone: the specs the task
  proposed or had approved, as Alondra stored them. They never read the worktree, so they draw
  the same in a test and in the daemon, and still draw once the worktree is gone.

  @id:reaches-nothing-outside @boundary:dependencies
  Scenario: The screens never reach the disk, the network, a program or a thread
    Given the files the component "task-specs-screen" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-only-on-spec-engine @boundary:dependencies
  Scenario: The only component the screens depend on is the spec engine
    Given the boundary of "task-specs-screen"
    When the components it depends on are listed
    Then they are exactly "spec-engine"
