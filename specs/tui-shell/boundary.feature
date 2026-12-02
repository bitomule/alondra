@spec:tui-shell.boundary
@decision:component-boundaries
@decision:shared-frames-are-components
Feature: What the terminal's frame may reach
  The terminal's frame is what every screen of the TUI shares: its state, its keys, the Inbox and
  its detail pane, the reader and the drawing of a view's sections. It hosts the screens of other
  components, so it depends on each of them, and none of them depends on it.

  @id:depends-on-the-screens-it-hosts @boundary:dependencies
  Scenario: The frame depends on the components whose screens it hosts
    Given the boundary of "tui-shell"
    When the components it depends on are listed
    Then they are exactly "account-usage", "delivery-card", "mac-inventory", "new-request-composer", "settings-screen", "task-screens", "task-specs-screen", "tui-commands", "tui-help-gauges", "tui-images", "tui-quit" and "view-protocol"
