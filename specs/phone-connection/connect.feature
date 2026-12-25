@spec:phone-connection.connect
@decision:a-given-up-attempt-ends-with-its-endpoint
Feature: The phone keeps one attempt to reach each Mac at a time
  The phone reaches the Mac over one iroh connection, and gives up on an attempt that does not
  answer in a few seconds to try again. An attempt it gave up on ends there: it never finishes
  later beside the one that replaced it. The same holds when the network changes or the app comes
  back while an attempt is in progress, and after a time in the background the phone starts from a
  fresh network endpoint instead of the one that slept with the app.

  @id:given-up-attempt-ends @unit
  Scenario: The Mac sees only the attempt that is still wanted
    Given a network that loses everything the phone sends
    And a phone that gave up on 2 attempts and is making the third
    When the network works again
    Then the phone is connected with the third attempt
    And in the next 4 seconds no packet of the first 2 attempts reaches the Mac

  @id:network-change-replaces-the-attempt @unit
  Scenario Outline: A network change replaces the attempt in progress
    Given an attempt in progress that was started by <starter>
    When the app is in front and the phone moves to another network
    Then at most 1 attempt is in progress at any moment
    And the Mac gets 1 hello

    Examples:
      | starter                          |
      | the app in front                 |
      | a notification in the background |

  @id:return-starts-fresh @unit
  Scenario: Coming back from the background starts from a fresh endpoint
    Given a phone that was connected and let its connection go in the background
    When the app comes back to the front
    Then its first attempt uses an endpoint opened after it came back
    And that endpoint has the same identity as before
