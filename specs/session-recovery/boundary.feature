@spec:session-recovery.boundary
@decision:a-session-is-resumed-only-when-it-can-open
Feature: What session recovery may reach
  Session recovery decides, from facts it reads before a host launches and from the typed cause
  with which a host ended, whether a task's session can be resumed, must start anew with a
  handover, or stops on a card. The decision and its causes are domain records. Reading the
  disk, running git, asking a provider about its saved conversation, starting a host and starting
  a new session are its caller's work, through the ports it already has, so the same state and
  the same answers always give the same decision, in a test and in the daemon.

  @id:reaches-nothing-outside @boundary:dependencies
  Scenario: The decision never reaches a program, the network or a thread
    Given the Rust files the component "session-recovery" owns
    When they are searched for "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-on-no-component @boundary:dependencies
  Scenario: Session recovery depends on no other component
    Given the boundary of "session-recovery"
    When the components it depends on are listed
    Then the list is empty
