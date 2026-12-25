@spec:app-resend.delivery
Feature: The apps send again on events and never send an expired request
  The iOS and Mac apps often lose the Mac for a while: the network changes, the app is
  suspended, the Mac restarts. What could not be sent is sent again when something happens
  that can change the outcome, never on a growing timer, and always with a seal the Mac still
  accepts. A silent retry is not announced before it has lasted 30 seconds.

  @id:sealed-again @unit
  Scenario: A request with less than 15 seconds left is sealed again before it leaves
    Given a read whose first send failed and whose seal has less than 15 seconds left
    When it is sent again
    Then it leaves under a new seal
    And the Mac receives no expired request

  @id:maybe-arrived @unit
  Scenario: A change that may have reached the Mac is never sealed again
    Given a change whose send failed after it may have arrived, with less than 15 seconds left on its seal
    When it is sent again
    Then nothing is sent under new bytes
    And its outcome is unknown

  @id:suspension-does-not-count @unit
  Scenario: Time suspended does not count against a deadline
    Given a change waiting for its answer
    When the app is suspended longer than the deadline
    Then the deadline has not passed

  @id:retries-on-events @unit
  Scenario: What failed is tried again on an event and never by itself
    Given a screen, a saved answer or the account check that failed, also because the account server is down
    When the Mac answers, the app returns to the front, a push arrives or the network changes
    Then it is tried again
    And between two events nothing is sent

  @id:kept-notice @unit
  Scenario: An answer kept from a notification is announced only after 30 seconds
    Given an answer given from a notification that could not reach the Mac
    When 30 seconds pass
    Then one notice says it will be sent
    And an answer that arrived before then shows no notice
