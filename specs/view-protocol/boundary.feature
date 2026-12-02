@spec:view-protocol.boundary
@decision:component-boundaries
@decision:shared-frames-are-components
Feature: What the protocol of views may reach
  The protocol of views is what the daemon sends and every client draws: views, their tabs,
  sections and items, the actions each allows, and the capabilities a client announces so it only
  gets the items it knows how to draw. It is data and its encoding only, so it reaches nothing
  outside and depends on no other component with specs.

  @id:reaches-nothing-outside @boundary:dependencies
  Scenario: The protocol never reaches the disk, the network, a program or a thread
    Given the files the component "view-protocol" owns
    When they are searched for "std::fs", "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The protocol depends on no other component
    Given the boundary of "view-protocol"
    When the components it depends on are listed
    Then the list is empty
