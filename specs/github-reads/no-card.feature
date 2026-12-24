@spec:github-reads.no-card
@decision:a-github-limit-holds-its-own-budget
Feature: A GitHub rate limit opens no card and hands nothing back
  A rate limit says nothing about a pull request: it is GitHub asking to come back later. While
  it lasts no pull request counts a failed read or close, the user gets no card about reading,
  merging or closing a pull request, and no delivery goes back to its node. A card that says
  Alondra cannot read a pull request closes by itself the first time Alondra reads that pull
  request, also when an earlier version or an earlier run of the daemon raised it.

  @id:no-card-while-limited @unit
  Scenario: Forty minutes of spent budget open no card about any pull request
    Given seven open pull requests of live tasks, one of them presented and its merge accepted
    When GitHub refuses every call for its primary limit for 40 minutes
    Then the user gets no card saying Alondra cannot read, merge or close a pull request
    And no delivery goes back to its node
    And no failed read or close is counted for any of the seven pull requests

  @id:merge-after-the-reset @unit
  Scenario: A merge accepted during the limit happens after the reset
    Given a pull request whose merge the user accepted while GitHub refused every call for its primary limit
    When GitHub's reset comes and GitHub answers again
    Then the pull request is merged into its base
    And the merge spent none of its tries during the limit

  @id:open-card-closes-on-a-read @unit
  Scenario: A card about an unreadable pull request closes on the first good read
    Given a card "Alondra cannot read PR owner/site#7 on GitHub" raised before the daemon restarted
    When the daemon restarts and GitHub answers its first read of owner/site#7
    Then the card is withdrawn
    And the user sees no card about owner/site#7

  @id:real-failures-still-count @unit
  Scenario: A pull request GitHub cannot report for another reason still raises its card
    Given an open pull request of a live task whose reads fail with "HTTP 502" and no rate limit
    When five rounds of the PR watcher read it
    Then the user gets one card saying Alondra cannot read that pull request

  @id:delivery-refused-names-the-reset @unit
  Scenario: A delivery GitHub's limit holds back is refused with the time GitHub reads again
    Given GitHub's GraphQL budget is held until 15:20:17 after a refusal for the primary limit
    When a node presents its final result with its open pull request owner/site#7 at 15:18:30
    Then the result is refused with code "github_unreachable" and a message that names GitHub's rate limit and the time 15:20:17
    And the message does not say that GitHub did not report the pull request
    And the user gets no card and the task's open cards stay as they were
