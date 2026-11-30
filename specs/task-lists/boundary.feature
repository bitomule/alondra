@spec:task-lists.boundary
Feature: What the task lists may reach
  The Tasks list and the search are built from the domain state and the live snapshot the
  daemon hands them, so the same state gives the same view in a test and in the daemon.

  @id:builders-reach-nothing-outside @boundary:dependencies
  Scenario: The list and search builders never reach the disk, the network, a program or a thread
    Given the files the component "task-lists" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used
