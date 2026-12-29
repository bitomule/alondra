@spec:task-lists.boundary @bazel
Feature: What the task lists may reach
  The Tasks list and the search are built from the domain state and the live snapshot the
  daemon hands them, so the same state gives the same view in a test and in the daemon. The
  daemon's routes, which only hand a request to those builders, belong to the component and are
  outside this limit.

  @id:builders-reach-nothing-outside
  Scenario: The list and search builders never reach the disk, the network, a program or a thread
    Given the modules that build the Tasks list and the search
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used
