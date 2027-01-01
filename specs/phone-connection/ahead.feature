@spec:phone-connection.ahead @bazel
Feature: The phone asks for what is in sight before it is tapped
  A tap on a card, a task or its specs should show them at once. While the app is open on wifi, the
  phone asks the Mac in advance for the screens the rows in sight lead to, so the content is already
  there when one is tapped. What the user opens always goes first, and mobile data is never used
  for it.

  Scenario Outline: What is in sight is there when it is tapped
    Given an app in front on wifi whose <list> has 3 rows in sight, each one asked for in advance
    When the user taps one of them
    Then its <screen> shows its content without waiting for the Mac

    Examples:
      | list               | screen |
      | Waiting for You    | card   |
      | Tasks              | task   |
      | open task          | specs  |

  Scenario Outline: Nothing is asked for in advance outside an open app on wifi
    Given 3 rows in sight
    When <case>
    Then the Mac gets 0 requests for the screens of those rows

    Examples:
      | case                                           |
      | the phone uses mobile data                     |
      | the phone uses the hotspot of another phone    |
      | the wifi has Low Data Mode on                  |
      | the phone has Low Power Mode on                |
      | the app is in the background                   |

  Scenario: What the user opens goes before what is asked for in advance
    Given 10 screens to ask for in advance
    When the user opens another screen
    Then at most 2 requests made in advance are in progress at any moment
    And the request of the screen the user opened goes before those not sent yet

  Scenario: A row already asked for is not asked for again while it stays the same
    Given a row whose screen was asked for in advance
    When it leaves the sight and comes back, and the Mac has not said that row changed
    Then the Mac gets 1 request for its screen in total

  Scenario: What was asked for in advance takes the place of nothing the user opened
    Given a phone that keeps the 50 cards and tasks the user opened last
    When 20 more are asked for in advance and the user opens none of them
    Then those 50 are still shown when the app opens without a network
