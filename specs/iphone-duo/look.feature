@bazel @spec:iphone-duo.look
Feature: How Alondra looks in each way of holding the iPhone Duo

  Scenario: Both halves are in use and the crease is clear
    Given a window as large as an open iPhone Duo, with no crease, with the crease down the screen like a book and with the crease across it like a laptop
    When a card, a short card, a task, a new request and Alondra with nothing waiting are drawn in each
    Then with no crease the list is on the left, with what waits above the tasks, and what is open is on the right
    And like a book the list is on one side of the crease and what is open on the other
    And like a laptop the text of the card is above the crease, and its answers and the list are below it
    And, leaving out the bar whose place the system chooses, the texts, buttons and titles drawn on the crease are 0, and each half shows some of them

  Scenario: The reply sits right over the keyboard
    Given a card with a half-written reply
    When the keyboard takes the bottom of the screen with the phone open, like a book and like a laptop
    Then the whole reply field, with what was written, is in the room the keyboard leaves, right above it
    And with the phone open and like a book the list stays beside the card

  Scenario: A notice covers no answer
    Given a card open beside the list
    When the notice that says an action is done shows with the phone open, like a book and like a laptop
    Then the whole notice is over the foot of the list
    And the buttons and the reply field of the card are all in view
