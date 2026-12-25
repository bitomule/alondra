@spec:relay.account-limits
Feature: What one account may ask of the shared relay
  Every account shares the relay, so what one account may make it store, write and send has a
  limit. An account past a limit is refused only what is new: it keeps what it has and can always
  remove a device or a Mac it holds. Other accounts are not affected.

  @id:devices-macs-and-ids @unit
  Scenario: An account holds a bounded number of devices, Macs and ids
    Given an account with 64 paired devices and 16 Macs
    When it pairs one more device or enrolls one more Mac
    Then each is refused as "account_limit_reached"
    And removing one it holds makes room for one new one
    And removed ids stay on record, up to 1024 device ids and 256 Mac ids, after which new ones are refused

  @id:unpaired-phones @unit
  Scenario: Phones that no pairing reaches are bounded
    Given an account with 40 Live Activity phones that no pairing reaches
    When another phone registers
    Then the account keeps the 16 newest of them and the one registering

  @id:change-budget @unit
  Scenario: Requests that change stored state have a budget
    Given an account that has just made 120 activity reports
    When it makes one more
    Then it is refused with status 429
    And one second later a report is accepted again

  @id:push-budget @unit
  Scenario: Pushes to Apple share one budget
    Given an account with one push left of its 120
    When its Mac sends two notifications
    Then the first is sent and the second is refused with status 429
    And a Live Activity push waits and goes out once the budget refills, one push per second

  @id:writes-keep-serving @unit
  Scenario: Writing state does not hold up other requests
    Given a relay with one request worker and a state write that has not finished
    When another change waits to be written
    Then the worker still serves other work
    And registering the same push again writes nothing
