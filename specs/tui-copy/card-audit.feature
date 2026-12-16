@spec:tui-copy.card-audit
Feature: A card says each thing once, and keeps its content
  The row of a card in a list, the open card, the header counts and the notice of what was seen
  are audited with captures of the real screen.

  @id:project-once-in-the-row
  Scenario: The project of a card appears once in its row
    Given a card titled "Parcel · Weekly improvements"
    When its row is drawn at 100 columns
    Then "Parcel" appears once in the row

  @id:title-once-when-open
  Scenario: An open card shows its title once
    Given a card titled "Weekly improvements"
    When the card is opened in the reader
    Then "Weekly improvements" appears once on the screen
    And the screen shows "Review the improvements"

  @id:open-card-keeps-its-content
  Scenario: An open card keeps its facts, checks, timeline and full report
    Given a card with the fact "PR: #42", the checks "All checks passed" and "Regression tests", the entry "Published" with "The release is available." and a report that says "measured outcome"
    When the card is opened in the reader on a screen 32 rows high
    Then the screen shows each of those texts

  @id:seen-notice-does-not-cover-the-next-card
  Scenario: The notice of a card seen does not cover the next card
    Given a card that was just marked seen and a next card titled "Next report"
    When the next card is shown
    Then "The next report stays readable." is on the screen

  @id:header-and-list-count-the-same
  Scenario: The header and the list count the same
    Given the Inbox holds one card and a new status says the Inbox holds zero
    When the status arrives before the list is refreshed
    Then the screen shows "Inbox 1" and "WAITING FOR YOU 1"
