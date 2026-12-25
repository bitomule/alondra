@spec:relay.request-capacity
Feature: One account cannot use up the relay's capacity for the others
  The relay remembers each signed request it accepted, so that the same request cannot be sent
  twice. Each account has its own room for 4096 of them, shared by its Macs and phones. A request is
  checked for its time and its signature before it touches what all accounts share.

  @id:each-account-its-own @unit
  Scenario: A full account does not leave the others without room
    Given a relay with room for 2 requests per account, two Macs of one account and one Mac of another
    When each Mac of the first account has one request accepted and then sends one more
    Then that third request is refused for lack of room
    And a request of the Mac of the other account is accepted

  @id:signature-checked-apart @unit
  Scenario: A wrong signature is refused without touching what accounts share
    Given the record of accepted requests that all accounts share cannot be used
    When a request signed with another key arrives
    Then it is refused as a wrong signature

  @id:absurd-time-is-skew @unit
  Scenario: A time no clock could show is refused as a clock out of step
    Given a relay whose clock reads a time in 2023
    When correctly signed requests arrive with the times 9223372036854775808 and 18446744073709551615 in milliseconds
    Then each is refused as a clock out of step
