@spec:task-specs-screen.boundary
Feature: What the screens of a task's specs may reach
  The screens of a task's specs are built from the domain's state alone: the specs the task
  proposed or had approved, as Alondra stored them. They never read the worktree, so they draw
  the same in a test and in the daemon, and still draw once the worktree is gone. The terminal
  draws them from the views the daemon sends, and draws their mockups through the terminal's one
  piece for images.

  @id:reaches-nothing-outside @boundary:dependencies
  Scenario: The screens never reach the disk, the network, a program or a thread
    Given the files the component "task-specs-screen" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-only-on-spec-engine @boundary:dependencies
  Scenario: The screens depend only on the spec engine and the terminal's images
    Given the boundary of "task-specs-screen"
    When the components it depends on are listed
    Then they are exactly "spec-engine" and "tui-images"
