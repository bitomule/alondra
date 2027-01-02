@spec:phone-connection.connect
@decision:a-given-up-attempt-ends-with-its-endpoint @bazel
Feature: The phone keeps one attempt to reach each Mac at a time
  The phone reaches the Mac over one iroh connection, and gives up on an attempt that does not
  answer in a few seconds to try again. An attempt it gave up on ends there: it never finishes
  later beside the one that replaced it. The same holds when the network changes or the app comes
  back while an attempt is in progress, and after a time in the background the phone starts from a
  fresh network endpoint instead of the one that slept with the app.

  @id:given-up-attempt-ends
  Scenario: The Mac sees only the attempt that is still wanted
    Given a network that loses everything the phone sends
    And a phone that gave up on 2 attempts and is making the third
    When the network works again
    Then the phone is connected with the third attempt
    And in the next 4 seconds no packet of the first 2 attempts reaches the Mac

  @id:network-change-replaces-the-attempt
  Scenario Outline: A network change replaces the attempt in progress
    Given an attempt in progress that was started by <starter>
    When the app is in front and the phone moves to another network
    Then at most 1 attempt is in progress at any moment
    And the Mac gets 1 hello

    Examples:
      | starter                          |
      | the app in front                 |
      | a notification in the background |

  @id:return-starts-fresh
  Scenario: Coming back from the background starts from a fresh endpoint
    Given a phone that was connected and let its connection go in the background
    When the app comes back to the front
    Then its first attempt uses an endpoint opened after it came back
    And that endpoint has the same identity as before

  Scenario Outline: What could not start is tried again on the next event
    Given an app that iOS started with the phone locked and that could not read its paired Macs
    When <event>
    Then the app reads its paired Macs again and connects, and the user presses nothing

    Examples:
      | event                                                    |
      | the app comes to the front for the first time            |
      | the app comes back to the front                          |
      | the phone is unlocked with the app in front              |
      | the network is back with the app in front                |

  Scenario: The open screens are asked for as soon as the connection opens
    Given an app that shows Waiting for You and an open card as it last had them, and a Mac that has not yet said what changed
    When the connection opens
    Then the Mac gets 1 request for each of the 2 screens before it says what changed
    And each one shows what the Mac sends as soon as it arrives
