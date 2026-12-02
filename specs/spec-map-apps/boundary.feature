@spec:spec-map-apps.boundary
@decision:specs-open-as-one-map
Feature: What the map of the specs in the iPhone and Mac apps may reach
  The iPhone and Mac apps draw the map of a task's specs the daemon builds, and move through it on
  their own. The views and the state that draw and move through the map never call the daemon
  themselves: every change they ask for goes out as an action of the map, through the app's
  existing transport, so the daemon stays the only one that decides what the map holds.

  @id:depends-only-on-the-map @boundary:dependencies
  Scenario: The only component the apps' map depends on is the screens of a task's specs
    Given the boundary of "spec-map-apps"
    When the components it depends on are listed
    Then they are exactly "task-specs-screen"

  @id:never-calls-the-daemon @boundary:dependencies
  Scenario: The map's views and state never reach the network themselves
    Given the files the component "spec-map-apps" owns
    When they are searched for "URLSession", "NWConnection", "OperationAPI" and "ViewTransport"
    Then none of them is used
