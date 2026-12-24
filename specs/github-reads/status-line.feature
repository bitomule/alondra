@spec:github-reads.status-line
@decision:a-github-limit-holds-its-own-budget
Feature: While GitHub limits reads the terminal shows one quiet line
  While GitHub holds the daemon's reads of pull requests (its GraphQL budget, or a secondary limit
  that holds every call), pull requests do not update and merges wait. The home
  header of the terminal says so in one line with the time the calls resume, in the reader's
  language, and the line goes away by itself at that time. It is not a card and sends no
  notification. The iPhone and Mac apps get the same line in a later change.

  @id:line-during-the-limit @unit
  Scenario: The header says until when GitHub limits reads
    Given GitHub refused a GraphQL read for its primary limit with its reset at 16:20 on the Mac's clock
    When the home screen is read in Spanish and in English
    Then its header shows "GitHub limita las lecturas hasta las 16:20" in Spanish and "GitHub limits reads until 16:20" in English, with a warning tone
    And the inbox has no card about GitHub's limit
    And no push notification is sent about it

  @id:line-goes-at-the-reset @unit
  Scenario: The line goes away when the calls resume
    Given the header shows that GitHub limits reads until 16:20
    When the clock reaches 16:20 and GitHub answers the next read
    Then the header no longer mentions GitHub

  @id:line-reads-well-in-the-terminal @look
  Scenario: The line reads well in the terminal
    Evidence: docs/captures/github-reads/*.png
    Criteria: the line is one short line, legible, and does not push the queue out of view
    Given captures of the terminal's home screen, in Spanish and in English, while GitHub limits reads and tasks wait in the queue
    When a person reads its header
    Then the line is one short line, legible, and does not push the queue out of view
