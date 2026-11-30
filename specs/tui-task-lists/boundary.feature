@spec:tui-task-lists.boundary
Feature: What the terminal's task lists may reach
  The terminal's search and pages reach the daemon only by asking views, so they behave the
  same against a test daemon and a real one.

  @id:reaches-only-views @boundary:dependencies
  Scenario: The search and the pages never reach the disk, the network, a program or a thread
    Given the files the component "tui-task-lists" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-only-on-task-lists @boundary:dependencies
  Scenario: The only component the terminal's task lists depend on is the task lists
    Given the boundary of "tui-task-lists"
    When the components it depends on are listed
    Then they are exactly "task-lists"
