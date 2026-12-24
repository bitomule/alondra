@spec:phone-push.low-priority-and-retry
Feature: Quiet pushes leave with low priority and a busy Apple does not lose them
  An alert that reaches the iPhone in silence asks the relay for low priority. When the relay
  answers that Apple is busy, the push goes back to the queue and is sent again while it is
  still worth it. A send whose outcome is unknown is never repeated, so the phone is not told
  twice.

  @id:quiet-asks-low-priority @unit
  Scenario: Only a quiet alert asks for low priority
    Given an approved phone registered for pushes
    When the Mac sends one alert with interruption level "passive", one "active" and one "time-sensitive"
    Then the relay receives "urgent" set to false for the passive alert
    And the relay receives the other two without an "urgent" field

  @id:busy-relay-delivers-once @unit
  Scenario: A busy answer is sent again and the card arrives once
    Given a card for the user and a relay that answers 503 "apns_retry_later" once and then 202
    When the Mac delivers the card and sends it again 30 seconds later
    Then the first attempt leaves it in the queue as retryable
    And the second leaves it as handed, after exactly 2 requests to the relay

  @id:retry-schedule @unit
  Scenario: Retries wait longer each time and stop after 10 minutes
    Given a push the relay could not hand to Apple
    When it has been trying for 0, 35, 160 and 300 seconds
    Then the next attempt is in 30, 120, 300 and 300 seconds
    And after 301 seconds there is no further attempt

  @id:unknown-outcome-not-repeated @unit
  Scenario: A send with an unknown outcome is not repeated
    Given a card for the user and a relay that closes the connection without answering
    When the Mac delivers the card
    Then the card is recorded as uncertain
    And it is no longer in the queue
