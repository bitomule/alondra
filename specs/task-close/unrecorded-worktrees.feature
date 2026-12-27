@spec:task-close.unrecorded-worktrees
@decision:an-ended-task-keeps-only-the-worktrees-the-user-kept
Feature: Worktrees an agent made on its own are found when its task ends
  An agent may create a worktree with git without telling Alondra, in its own repository or
  in another one. At the end of the task, Alondra lists the worktrees of every repository it
  knows as a project and of the local checkout of every repository of the task's pull
  requests, and takes as the task's the ones whose folder is named after the task or whose
  branch is the head branch of one of its pull requests. It releases them with the same
  rules as the worktrees it recorded.

  @id:found-by-folder-name @unit
  Scenario: A worktree in another repository named after the task
    Given task "t-a" whose agent ran "git worktree add other/.claude/worktrees/t-a" and Alondra recorded only "repo/.claude/worktrees/t-a"
    And "other" is a project Alondra knows
    And nothing is unsaved in either
    When "t-a" ends
    Then neither folder exists
    And "t-a" records "other/.claude/worktrees/t-a" as removed

  @id:found-by-pull-request-branch @unit
  Scenario: A worktree on the branch of one of the task's pull requests
    Given task "t-a" with pull request "example/other#3" from branch "fix/output-base"
    And a worktree "other/scratch/fix" on branch "fix/output-base" that Alondra never recorded
    When "t-a" ends
    Then the folder "other/scratch/fix" does not exist

  @id:unsaved-found-joins-the-card @unit
  Scenario: Unsaved work in a found worktree goes to the same card
    Given task "t-a" whose unrecorded worktree "other/.claude/worktrees/t-a" holds 1 commit on no remote
    When "t-a" ends
    Then the folder is still on disk
    And the unsaved work card of "t-a" names "other/.claude/worktrees/t-a" with "1 commit not pushed"

  @id:never-another-tasks @unit
  Scenario Outline: A worktree that is not the task's is never touched
    Given task "t-a" ends and <worktree> exists with nothing unsaved
    When the close of "t-a" finishes
    Then that worktree is still on disk

    Examples:
      | worktree                                                           |
      | the worktree "other/.claude/worktrees/t-ab" of live task "t-ab"    |
      | a worktree on the head branch of a pull request of live task "t-b" |
      | the main checkout of "other" on branch "fix/output-base"           |

  @id:missing-checkout-is-skipped @unit
  Scenario: A repository of a pull request with no local checkout
    Given task "t-a" with pull request "example/remote-only#1" and no local checkout of "example/remote-only"
    When "t-a" ends
    Then "t-a" is done
    And its other worktrees are released

  @id:one-listing-per-repository @unit
  Scenario: Each repository is listed once per close
    Given task "t-a" with pull requests in "example/repo" and "example/other", and 3 projects Alondra knows that include both
    When "t-a" ends
    Then git is asked for the worktree list of each of the 3 repositories exactly once
