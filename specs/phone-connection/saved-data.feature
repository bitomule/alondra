@spec:phone-connection.saved-data
Feature: What the phone shows before the Mac confirms it is marked as saved
  While the phone connects it keeps showing the last cards and tasks it had. They may be out of
  date, so they are marked as saved, with the time the Mac last confirmed them, until the Mac says
  they are current or sends newer ones. The mark goes only once the queue on screen is the Mac's.
  A saved card can still be answered: the Mac decides whether it was still waiting.

  @id:background-is-not-connected @bazel
  Scenario: The app never comes back saying it is connected
    Given a connected phone showing its cards
    When the app goes to the background, its connection closes, and the app comes back
    Then the phone says it is connecting until the Mac answers
    And no reason for a lost connection is shown because of the time in the background

  @id:saved-line @bazel
  Scenario Outline: The line under the title says the data is saved
    Given cards the Mac last confirmed today at 8:44
    When the phone is <state>
    Then the line under the title of Waiting for You, of Tasks and of an open card reads "<line>" in <language>

    Examples:
      | state                                        | language | line                          |
      | connecting                                   | English  | Saved 8:44 AM · connecting…   |
      | connecting                                   | Spanish  | Guardado 8:44 · conectando…   |
      | connected and has not caught up with the Mac | English  | Saved 8:44 AM · updating…     |
      | connected and has not caught up with the Mac | Spanish  | Guardado 8:44 · actualizando… |

  @id:mark-goes-when-current @bazel
  Scenario: A card that was already settled leaves before the mark does
    Given saved cards "a" and "b", and a Mac where "a" no longer waits
    When the phone connects
    Then the first question the phone asks the Mac is answered at once instead of waiting for a change
    And the mark is still shown while "a" is on screen
    And the mark goes once the queue holds only "b"

  @id:mark-goes-with-nothing-new @bazel
  Scenario: The mark goes when nothing changed on the Mac
    Given saved cards that are the same on the Mac
    When the phone connects
    Then the mark goes with the Mac's first answer

  @bazel
  Scenario: The mark goes over a queue opened from a notification
    Given a queue opened by tapping the notification of a card, with that card first, marked as saved
    When the phone connects and nothing changed on the Mac
    Then the phone asks what changed in that queue and not in the one it replaced
    And the mark goes with the Mac's first answer
    And the next time the connection is lost, the saved time is the time of that answer

  @id:saved-cards-look-saved @capture
  Scenario: Saved cards look different from current ones
    Evidence: docs/captures/phone-connection/*.png
    Criteria: while connecting, the line under the title gives the time of the saved data
    Criteria: the cards are visibly muted next to the same cards when current, and still read well
    Given the phone connecting with saved cards, in light and dark
    When Waiting for You and an open card are captured
    Then the line under the title gives the time of the saved data
    And the cards are visibly muted next to the same cards when current, and still read well
