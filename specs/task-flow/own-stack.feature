@spec:delivered-prs.own-stack
@decision:a-task-delivers-every-pull-request-it-opens
Feature: A task delivers a stack of its own pull requests, whole or from the bottom
  A task may stack its pull requests: each one targets the branch of the one below it, and the
  lowest targets the base branch of the task. A pull request of a task in stages may therefore
  target the branch of another pull request of the same task and repository, while that one is
  open or merged; any other branch is still refused.

  The task chooses what it delivers. A final result whose pull request target gives no commit
  takes every open pull request of the task. One that names a pull request by its commit delivers
  it and every other open pull request of the task except those stacked above the ones it names:
  they are left out, no check reads them, and the task goes on with them once the delivered ones
  merge. A pull request that is not above a named one is never left out. The approved specs only
  a pull request above carries, open or closed, are not asked of the ones below.

  When a pull request of the task merges or closes, the notice its agent gets counts the pull
  requests of the task still open, whether a delivery carried them or not.

  Background:
    Given a task in stages of repository "owner/app" whose base branch is "main"
    And its open pull request "owner/app#1" goes from the branch "parser" to "main"
    And its open pull request "owner/app#2" goes from the branch "printer" to "parser"

  @id:whole-stack @unit
  Scenario: The whole stack is delivered
    Given the commits of both pull requests have nothing left to validate and hold the approved specs
    When the task presents both pull requests as its final result
    Then the result is accepted
    And the user has one card for "owner/app#1" and one card for "owner/app#2"

  @id:registered-on-its-own-branch @unit
  Scenario: A pull request that targets the branch of another one of the task is registered
    When the task registers "owner/app#3", which goes from the branch "formatter" to "printer"
    Then "owner/app#3" belongs to the task

  @id:another-branch-is-refused @unit
  Scenario Outline: A pull request that targets any other branch is still refused
    Given "owner/app#3" goes from the branch "formatter" to <branch>
    When the task registers "owner/app#3"
    Then it is refused with "pr_base_unexpected"

    Examples:
      | branch                                                                        |
      | a branch no pull request of the task has                                      |
      | the branch of a pull request another task owns                                |
      | the branch of a pull request of the task that was closed without merging      |

  @id:only-the-lowest @unit
  Scenario: Only the lowest is delivered while the one above is unfinished
    Given the commit of "owner/app#1" has nothing left to validate
    And the commit of "owner/app#2" has suites that did not pass and no worktree of the task is at it
    And an approved spec file is carried only by "owner/app#2"
    When the task presents "owner/app#1" by its commit as its final result
    Then the result is accepted
    And the user has a card for "owner/app#1" and none for "owner/app#2"

  @id:goes-on-with-the-rest @unit
  Scenario: The task goes on with the ones it left out
    Given the task delivered only "owner/app#1" and the user accepted it
    When "owner/app#1" merges
    Then the task is not done
    And its agent is told that one pull request of the task is left to merge

  @id:one-not-above-is-taken @unit
  Scenario: An open pull request that is not above the named one is delivered too
    Given the open pull request "owner/app#3" of the task goes from the branch "docs" to "main"
    When the task presents "owner/app#1" by its commit as its final result
    Then the delivery carries "owner/app#1" and "owner/app#3" and not "owner/app#2"

  @id:the-one-below-is-taken @unit
  Scenario: Naming the one above delivers the one below too
    When the task presents "owner/app#2" by its commit as its final result
    Then the delivery carries "owner/app#1" and "owner/app#2"

  @id:no-commit-takes-all @unit
  Scenario: A target without a commit takes every open pull request
    When the task presents a pull request without its commit as its final result
    Then the delivery carries "owner/app#1" and "owner/app#2"

  @id:the-one-above-closed @unit
  Scenario: The lowest is delivered without the specs of the one above, closed without merging
    Given an approved spec file is carried only by "owner/app#2"
    And "owner/app#2" was closed without merging
    When the task presents "owner/app#1" as its final result
    Then the result is not refused with "specs_differ"

  @id:notice-counts-the-open-ones @unit
  Scenario: Closing the one above says the lowest is still open
    Given the task has presented no final result
    When "owner/app#2" is closed without merging
    Then the notice its agent gets says that one pull request of the task is left to merge
