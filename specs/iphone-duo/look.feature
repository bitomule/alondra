@capture @spec:iphone-duo.look
Feature: How Alondra looks in each way of holding the iPhone Duo

  Scenario: Both halves are in use and the crease is clear
    Criteria: open, the list is on the left with what waits above the tasks, and what is open is on the right
    Criteria: like a book, the list is on one side of the crease and what is open on the other, with no text, button or title on the crease
    Criteria: like a laptop, the text of the card is above the crease, and its answers and the list are below it
    Criteria: no half is empty, also with a short card and with nothing waiting
    Criteria: the background continues under the bar of the right edge
    Evidence: docs/captures/iphone-duo/*.png
    Given an iPhone Duo open, half open like a book, half open like a laptop and closed
    When a card, a task and a new request are captured in each
    Then every capture shows the list, what is open and the crease clear

  Scenario: The reply sits right over the keyboard
    Criteria: in every capture with the keyboard the whole reply field shows just above it, with what was written
    Criteria: with the phone open or like a book the list stays beside the card while the keyboard shows
    Evidence: docs/captures/iphone-duo/*keyboard*.png
    Given a card with a half-written reply
    When the keyboard is open in each way of holding the phone
    Then the reply field is just above the keyboard

  Scenario: A notice covers no answer
    Criteria: the notice that says an action is done shows whole over the foot of the list
    Criteria: the buttons and the reply field of the card stay in sight while it shows
    Evidence: docs/captures/iphone-duo/*notice*.png
    Given a card open beside the list
    When it is answered in each way of holding the phone
    Then the notice shows over the list
