@spec:session-recovery.boundary
@decision:a-session-resumes-only-on-proof-of-its-conversation
Feature: What the decision to resume a session may reach
  Whether a task's session resumes or goes on in a new session is decided from the domain's
  state and what each provider answers through its port about the saved conversation. The
  decision itself starts no program, opens no connection and starts no thread: asking a
  provider, starting a host and starting a new session are its caller's work, so the same
  state and the same answers always give the same decision, in a test and in the daemon.

  @id:reaches-nothing-outside @boundary:dependencies
  Scenario: The decision never reaches a program, the network or a thread
    Given the files the component "session-recovery" owns
    When they are searched for "std::process", "std::net" and "std::thread"
    Then none of them is used

  @id:depends-on-no-component @boundary:dependencies
  Scenario: The session recovery depends on no other component
    Given the boundary of "session-recovery"
    When the components it depends on are listed
    Then the list is empty
