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

  @unit
  Scenario Outline: An answer the Mac never got is sent again and done once
    Given an answer with text whose send failed over <route> after it may have arrived
    When the app asks the Mac for it and the Mac says it has no record of it
    Then the same answer is sent again under the same id
    And the Mac does it once, with the whole text
    And no error is shown

    Examples:
      | route                     |
      | the home network or relay |
      | the Mac's own app         |

  @unit
  Scenario: An answer that waits its turn on the Mac is never reported as missing
    Given an answer that reached the Mac and waits there for another action to end
    When the app asks the Mac for it
    Then the Mac says it is in progress
    And once the other action ends the answer is done once, and asking again gives its result

  @unit
  Scenario: A connection cut while an answer is prepared waits for the next event
    Given an answer with text whose first contact with the Mac is cut by the connection, not by the user
    When the Mac answers again
    Then the answer is sent once, with the whole text
    And no error is shown

  @unit
  Scenario Outline: An answer this device cannot keep says why and leaves the text on the card
    Given an answer with the text "Try the second build"
    When it cannot be prepared because <problem>
    Then nothing is sent
    And the card still holds "Try the second build"
    And the error reads "<message>"

    Examples:
      | problem                                           | message                                                                                         |
      | the answers saved on the device cannot be written | Alondra couldn’t save your answer on this device. Nothing was sent; your text is still here.     |
      | too many answers still wait for the Mac           | Too many answers are still waiting for your Mac. Nothing was sent; your text is still here.      |

  @unit
  Scenario Outline: The text of an answer to a card that is no longer open is not lost
    Given a card answered with the text "Try the second build" that <card> before the answer arrived
    When the Mac answers that the card is no longer available
    Then <text>
    And the notice reads "<notice>"

    Examples:
      | card                       | text                                                                              | notice                                                                                          |
      | another open card replaced | the new card comes to the front with "Try the second build" written and not sent  | This card was replaced by a newer one. Your text is in it: read it and send it again.             |
      | was withdrawn              | the notice stays until the user closes it and copies "Try the second build"       | Your answer wasn’t sent: this card is no longer on your Mac. You can copy your text.             |

  @unit
  Scenario Outline: The Mac's log says why an app could not deliver an answer
    Given an app of kind <client> whose answer with text failed while <stage>
    When the app next reaches the Mac
    Then one line of the Mac's log holds "app delivery failed: client=<client> stage=<logged>", the kind of failure and its code
    And the line holds neither the text, the card's id, the device's id nor its name

    Examples:
      | client | stage                | logged  |
      | ios    | it was prepared      | prepare |
      | mac    | it was being sent    | send    |
