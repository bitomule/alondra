@spec:delivered-prs.stacked-delivery
@decision:branch-update/a-merged-stack-is-rebased-onto-the-default-branch
Feature: Every pull request of a stack reaches the user at once, in order
  A delivery may hold pull requests stacked one on another, or a task may stack on another
  task's pull request. Either way the user gets one card per pull request as soon as it is
  delivered, never later. The cards come in the order of the stack, from the one that targets
  the default branch up. The user may accept any of them at any time; a pull request accepted
  while the one below is still open waits in line and is merged, without asking again, once
  everything below it has merged.

  Background:
    Given task "t1" registered pull requests 2, 3 and 4 in "owner/lib"
    And pull request 2 targets "main", 3 targets the branch of 2 and 4 targets the branch of 3

  @id:all-cards-at-once @unit
  Scenario: A delivery of a stack gives one card per pull request at once, in stack order
    When "t1" presents its final result with the targets 2, 3 and 4
    Then the user has three cards, for pull requests 2, 3 and 4, in that order in the inbox
    And one push is sent for the delivery

  @id:stacked-task-card-at-once @unit
  Scenario: A task stacked on another task's open pull request has its card at once
    Given task "t2" is stacked on pull request 2 of "t1", which is open
    And "t2" registered pull request 7 that targets the branch of pull request 2
    When "t2" presents its final result with the target 7
    Then the user has the card of pull request 7 right away, after the card of pull request 2
    And one push is sent for that delivery

  @id:accepted-above-waits-in-line @unit
  Scenario: A pull request accepted above an open one waits and merges after it
    Given "t1" delivered pull requests 2, 3 and 4
    And the user accepted pull request 3 while pull request 2 is open
    When Alondra looks at the pull requests to merge them
    Then pull request 3 is not merged and its card says it waits for pull request 2
    And when the user accepts pull request 2 and it merges, pull request 3 is merged without another card

  @id:closed-below-holds-above @unit
  Scenario: A pull request above one closed without merging is never merged
    Given "t1" delivered pull requests 2, 3 and 4 and the user accepted all three
    And pull request 2 was closed on GitHub without merging
    When Alondra looks at the pull requests to merge them
    Then pull requests 3 and 4 are not merged
    And the node of "t1" is told that pull request 2 was closed and 3 and 4 stack on it
