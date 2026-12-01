@spec:github-reads.status-line
@decision:a-github-limit-waits-for-its-reset
Feature: While GitHub limits reads the apps show one quiet line
  While GitHub holds the daemon's calls, pull requests do not update and merges wait. The home
  header of the iPhone, the Mac and the terminal says so in one line with the time the calls
  resume, in the reader's language, and the line goes away by itself at that time. It is not a
  card and sends no notification.

  @id:line-during-the-limit
  Scenario: The header says until when GitHub limits reads
    Given GitHub refused a call for its primary limit with its reset at 16:20 on the Mac's clock
    When the home screen is read in Spanish and in English
    Then its header shows "GitHub limita las lecturas hasta las 16:20" in Spanish and "GitHub limits reads until 16:20" in English, with a warning tone
    And the inbox has no card about GitHub's limit
    And no push notification is sent about it

  @id:line-goes-at-the-reset
  Scenario: The line goes away when the calls resume
    Given the header shows that GitHub limits reads until 16:20
    When the clock reaches 16:20 and GitHub answers the next read
    Then the header no longer mentions GitHub

  @id:line-on-every-app @judged:capture @evidence:crates/scenarios/cases/github-rate-limit-waits-for-the-reset-without-a-card/checkpoints/**
  Scenario: The line reads well on the iPhone, the Mac and the terminal
    Given the checkpoints of the scenario where GitHub limits reads for 40 minutes
    When a person reads the home header of each app in Spanish and in English
    Then the line is one short line, legible, and does not push the queue out of view
