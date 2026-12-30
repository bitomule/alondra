@spec:phone-connection.launch
@decision:the-phone-keeps-its-last-screens @bazel
Feature: The phone opens with what it last had and reaches the Mac by the shortest way
  Opening the app shows the last screens it had at once, marked as saved, while it connects. It
  waits neither for the Mac nor for the account server to show them, and at home it connects to the
  Mac without going out to the internet.

  Scenario: The app opens with its saved screens
    Given a phone that had Waiting for You, Tasks and an open card, and whose app was closed
    When the app opens and nothing answers on the network
    Then the three show what they had, marked as saved with the time the Mac last confirmed them

  Scenario: The 50 last cards and tasks are kept
    Given a phone that opened 51 cards and tasks, one after another
    When the app is closed and opens again without a network
    Then the 50 opened last show what they had
    And the first one waits for the Mac

  Scenario: A screen is saved only for the Mac it came from
    Given saved screens of two paired Macs
    When the app opens with the second one chosen
    Then only the screens of the second one are shown

  Scenario Outline: Saved screens go when this phone loses the right to them
    Given saved screens of a paired Mac
    When <event>
    Then the phone keeps no saved screen of that Mac

    Examples:
      | event                                           |
      | the user signs out of the account it belongs to |
      | the user forgets that Mac on the phone          |
      | the Mac says it no longer accepts this phone    |

  Scenario: What is saved stays on the phone and protected
    Given a card with text and an attachment that was opened
    When its screen is saved
    Then the file is protected by iOS until the phone is first unlocked and is left out of backups
    And the attachment is not saved

  Scenario: Saved screens this version cannot read are as if there were none
    Given saved screens written in a form this version of the app does not read
    When the app opens
    Then it asks the Mac for its screens and shows no error

  Scenario: The app does not wait for the account server to open
    Given a phone with a Mac paired through an account, and an account server that does not answer
    When the app opens
    Then its saved screens are shown and the Mac gets the phone's first request

  Scenario Outline: The account is checked behind the open app
    Given an app that opened before its account was checked
    When the account server <answer>
    Then <outcome>

    Examples:
      | answer                         | outcome                                                                   |
      | confirms the same account      | nothing on screen changes and no screen is asked for again                |
      | says the session has expired   | the app says so and asks to sign in, and its saved screens are not shown  |
      | names another account          | the Macs of the first account and their saved screens leave the phone     |

  Scenario: At home the phone connects without the relay
    Given a phone that once learned the Mac's addresses on this network
    When the app opens and neither the relay nor the account server answers
    Then the phone connects to the Mac at one of those addresses
    And the Mac answers its first request

  Scenario: Away from home the addresses of the home network delay nothing
    Given a phone that knows addresses of the Mac that do not answer from where it is
    When the app opens and the relay answers
    Then the phone connects through the relay on its first attempt

  Scenario Outline: Opening a screen asks the Mac for it once
    Given an app that has just connected to a Mac that says what it can do
    When <screen> opens for the first time
    Then the Mac gets 1 request for that screen

    Examples:
      | screen          |
      | Waiting for You |
      | Tasks           |
      | a card          |
      | a task          |
