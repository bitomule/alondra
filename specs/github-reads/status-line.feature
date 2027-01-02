@spec:github-reads.status-line
@decision:a-github-limit-holds-its-own-budget
Feature: While GitHub limits reads the terminal shows one quiet line
  While GitHub holds the daemon's reads of pull requests (its GraphQL budget, or a secondary limit
  that holds every call), pull requests do not update and merges wait. The home
  header of the terminal says so in one line with the time the calls resume, in the reader's
  language, and the line goes away by itself at that time. It is not a card and sends no
  notification. The iPhone and Mac apps show the same line the daemon wrote, under their header,
  unless a more serious notice (usage limit, no Claude session) is already there.

  @id:line-during-the-limit @bazel
  Scenario: The header says until when GitHub limits reads
    Given GitHub refused a GraphQL read for its primary limit with its reset at 16:20 on the Mac's clock
    When the home screen is read in Spanish and in English
    Then its header shows "GitHub limita las lecturas hasta las 16:20" in Spanish and "GitHub limits reads until 16:20" in English, with a warning tone
    And the inbox has no card about GitHub's limit
    And no push notification is sent about it

  @id:line-goes-at-the-reset @bazel
  Scenario: The line goes away when the calls resume
    Given the header shows that GitHub limits reads until 16:20
    When the clock reaches 16:20 and GitHub answers the next read
    Then the header no longer mentions GitHub

  @id:line-reads-well-in-the-terminal @bazel
  Scenario: The line takes one row of the terminal and leaves the queue in view
    Given the terminal's home screen at 80 and at 160 columns while GitHub limits reads and tasks wait in the queue
    When it is drawn in Spanish and in English
    Then the line takes one row at the top of the screen with its text whole
    And the first card of the queue is in view

  @id:line-on-every-app @bazel
  Scenario: The apps keep the line the daemon wrote and show it without changing its words
    Given a header status from the daemon carrying the line "GitHub limita las lecturas hasta las 16:20" with a warning tone
    And another header status that carries none
    When the apps decode both
    Then the first keeps the line exactly as written and the second has no GitHub line
    And the line is independent of the usage limit and session wait notices

  @id:line-reads-well-on-the-iphone @bazel
  Scenario: The line takes one row under the header of the iPhone and leaves the card in view
    Given the iPhone's Waiting for You screen while GitHub limits reads, with a question waiting
    When it is drawn in English and in Spanish
    Then the line takes one row under the header, whole and in the language of the screen
    And the card of the question is in view
