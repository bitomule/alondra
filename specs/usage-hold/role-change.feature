@spec:usage-hold.role-change
@decision:a-usage-hold-moves-when-waiting-loses-the-cache
Feature: A change of role waits for its account's usage limit instead of asking the user
  A task in stages that is owed a change of role (the approved plan goes to the implementer) needs
  an account with room to start the next agent. When every account that can serve it has reached a
  usage limit and has told when it resets, the task is not in trouble: it waits for the account and
  the change starts by itself once the reset passes. The user gets no card about its host closing
  meanwhile, because the change of role, not an outage, is what the task waits for. No clock sends
  it back while the limit stands; the event is the reset time the account already announced.

  @id:host-closing-while-no-account-has-room-raises-no-card @unit
  Scenario: The host of a task owed a change of role closes while its only account is at its limit
    Given a task in stages whose plan the user approved on the Claude account "Personal"
    And "Personal" reached its 5-hour limit and said it resets in 1 hour
    When the host of the task closes and no host replaces it
    Then no card about the task is open for the user
    And the task is not paused

  @id:change-starts-at-the-reset @unit
  Scenario: The change of role starts when the announced reset passes and not before
    Given a task in stages whose plan the user approved on the Claude account "Personal"
    And "Personal" reached its 5-hour limit and said it resets in 1 hour
    And the host of the task closed
    When 20 minutes pass
    Then no host starts for the task and no card about it is open
    And when the reset passes exactly one host starts for the task, as its implementer, with no card about it
