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

  @id:line-reads-well-in-the-terminal @capture
  Scenario: The line reads well in the terminal
    Evidence: docs/captures/github-reads/*.png
    Criteria: the line is one short line, legible, and does not push the queue out of view
    Given captures of the terminal's home screen, in Spanish and in English, while GitHub limits reads and tasks wait in the queue
    When a person reads its header
    Then the line is one short line, legible, and does not push the queue out of view

  @id:line-on-every-app @bazel
  Scenario: The apps keep the line the daemon wrote and show it without changing its words
    Given a header status from the daemon carrying the line "GitHub limita las lecturas hasta las 16:20" with a warning tone
    And another header status that carries none
    When the apps decode both
    Then the first keeps the line exactly as written and the second has no GitHub line
    And the line is independent of the usage limit and session wait notices

  @id:line-reads-well-on-the-iphone @capture
  Scenario: The line reads well on the iPhone in both languages and appearances
    Evidence: apple/Testing/Snapshots/Tests/__Snapshots__/TriageSnapshotTests/test_githubLimit*.png
    Criteria: the line is one short line under the header, legible, in the language of the screen, and does not push the card out of view
    Given captures of the iPhone's Waiting for You screen while GitHub limits reads, with a question waiting, in English and in Spanish, in light and dark
    When a person reads them
    Then the line is one short line under the header, legible, in the language of the screen, and does not push the card out of view
