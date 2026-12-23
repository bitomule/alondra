@spec:relay.device-gate
Feature: What holds other requests while the relay changes its devices
  A change of the enrolled Macs and iPhones happens one at a time and holds the other requests
  back. It holds them only for requests that proved who they are, and only for the change itself.

  @id:unauthenticated-never-waits @unit
  Scenario: A request that does not authenticate is refused at once
    Given a request that reads the enrolled devices is in progress
    When an unsigned or wrongly signed request asks to enroll an iPhone, remove a device or change an address of a Mac or iPhone
    Then it answers 401 without waiting for the request in progress

  @id:removed-while-waiting @unit
  Scenario: A Mac removed while its request waits changes nothing
    Given an authenticated request of a Mac to enroll an iPhone is waiting for its turn
    When the Mac is removed before the turn comes
    Then the request answers 401
    And the iPhone is not enrolled

  @id:removal-does-not-wait-for-apns @unit
  Scenario: Other requests go on while Apple answers the pushes of a removal
    Given an iPhone whose Live Activity shows two Macs
    When one Mac is removed and Apple has not answered the push that drops it
    Then other requests read the enrolled devices
    And the removal answers 204 once Apple answers
