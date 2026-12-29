@spec:spec-map-apps.boundary
@decision:task-specs-screen/spec-cards-open-on-their-summary @bazel
Feature: What the map of the specs in the iPhone and Mac apps may reach
  The iPhone and Mac apps draw the map of a task's specs the daemon builds, and move through it on
  their own. The views and the state that draw and move through the map never call the daemon
  themselves: every change they ask for goes out as an action of the map, through the app's
  existing transport, so the daemon stays the only one that decides what the map holds.

  @id:never-calls-the-daemon
  Scenario: The map's views and state never reach the network themselves
    Given the files of the apps that draw the map or keep its state
    When they are searched for "URLSession", "NWConnection", "OperationAPI" and "ViewTransport"
    Then none of them is used
