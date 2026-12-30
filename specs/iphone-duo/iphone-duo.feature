@bazel
Feature: iPhone Duo
  The iPhone Duo has an outer display and an inner one that folds down the middle. While it is only
  partly open the system reserves a band along the crease. Alondra has an arrangement for each way of
  holding it: a stack of cards, a list beside what is open, one on each side of a crease that runs
  down the screen like a book, and what is read above a crease that runs across it like a laptop,
  with what is touched below.

  Scenario Outline: The room of the window and the crease choose the arrangement
    The model of the phone never decides: half of an open phone beside another app is as narrow as a
    closed one.
    Given a window <width> points wide and <height> points high
    When its crease is <crease>
    Then the arrangement is <arrangement>

    Examples:
      | width | height | crease                                     | arrangement           |
      | 466   | 678    | absent                                     | the stack of cards    |
      | 440   | 956    | absent                                     | the stack of cards    |
      | 956   | 440    | absent                                     | the stack of cards    |
      | 475   | 669    | absent                                     | the stack of cards    |
      | 951   | 649    | absent                                     | the list beside it    |
      | 669   | 951    | absent                                     | the list beside it    |
      | 951   | 649    | a band down the screen, 455.5 to 495.5     | like a book           |
      | 669   | 951    | a band across the screen, 455.5 to 495.5   | like a laptop         |
      | 951   | 649    | a band along the trailing edge             | the list beside it    |

  Rule: Something is always open beside the list
    When: the window has room for the list
    Then: the other side shows a card, a task or a new request, never an empty half

    Scenario: The card in front is open
      Given two cards that wait and the stack of cards on screen
      When the window gets room for the list
      Then the first card is open and its row is marked in the list

    Scenario: The next card opens after an answer
      Given two cards that wait, with the first open beside the list
      When the first is answered
      Then the second is open and its row is marked in the list

    Scenario: The next card opens after an answer given once the phone is folded
      Given two cards that wait, with the first open beside the list since the app started
      When the phone is folded like a laptop and the first is answered
      Then the second is open and its row is marked in the list

    Scenario: With no card waiting the task in progress is open
      Given no card that waits, one queued task and one task in progress
      When the window gets room for the list
      Then the task in progress is open

    Scenario: A card that arrives takes the place of that task
      Given no card that waits and the task in progress open by itself
      When a card arrives
      Then the card is open

    Scenario: With no cards and no tasks a new request is open
      Given no card that waits and no task
      When the window gets room for the list
      Then the new request is open, ready to write

    Scenario: A task opened from the list takes the place of the card
      Given a card open beside the list
      When a task is chosen in the list
      Then the task is open and the list stays beside it

  Rule: Changing how the phone is held loses nothing
    When: the phone is opened, folded, turned or closed
    Then: the same thing stays open with what was written on it

    Scenario: A half-written reply follows its card through every arrangement
      Given the second card open beside the list with the reply "Half a reply"
      When the phone goes from open to a book, to a laptop, to closed and to open again
      Then that card is the one in front in each of them, with the reply "Half a reply"

    Scenario: A task stays open when the phone is closed
      Given a task open beside the list
      When the phone is closed
      Then Tasks is the tab on screen, with that task open

  Rule: Two windows
    When: Alondra is open in two windows
    Then: each keeps its own work and both share the connection to the Mac

    Scenario: Alondra can be open in two windows
      Given the iPhone app as it is built
      When the system reads what it allows
      Then it allows more than one window
      And it allows portrait and both landscape orientations

    Scenario Outline: The connection to the Mac lasts while a window is in front
      Given <before> windows of Alondra in front and connected to the Mac
      When one of them goes to the background
      Then the connection to the Mac <connection>

      Examples:
        | before | connection |
        | 2      | stays open |
        | 1      | is closed  |

    Scenario: Writing in one window leaves the other as it was
      Given two windows with the same card open and no reply written
      When "Half a reply" is written in the first
      Then the reply in the second is empty
