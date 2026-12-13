@spec:session-recovery.boundary
@decision:a-session-is-resumed-only-when-it-can-open
Feature: What session recovery may reach
  Session recovery decides, from facts it reads before a host launches, whether a task's
  session can be resumed, must start anew with a handover, or cannot start at all. The
  decision and its causes are domain records; reading the disk and running git is done by the
  caller through the ports it already has.

  @id:depends-on-no-component @boundary:dependencies
  Scenario: Session recovery depends on no other component
    Given the boundary of "session-recovery"
    When the components it depends on are listed
    Then the list is empty
