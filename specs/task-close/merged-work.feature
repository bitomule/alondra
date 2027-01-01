@spec:task-close.merged-work
@decision:a-task-whose-work-is-merged-ends-by-itself @bazel
Feature: A task whose work is merged ends by itself
  A task that is paused or waiting when the last of its pull requests is merged ends as
  delivered on its own, whether or not it presented a final result. The event is the merge
  Alondra observes, or the daemon's start for a task already in that state; there is no
  timer. A task whose agent is in the middle of a turn only gets the merged notice, as
  before, and a task that still owes work after the merge does not end by itself.

  @id:waiting-task-ends
  Scenario Outline: A paused or waiting task ends when its last pull request is merged
    Given task "t-a" <state>, with pull request "example/repo#7" open and no final result
    When Alondra observes "example/repo#7" merged
    Then "t-a" is done
    And the history of "t-a" says it ended because its work was merged in "example/repo#7"
    And every open card of "t-a", its pause card included, is withdrawn
    And the worktrees of "t-a" are released as "task-close.worktree-removal" says

    Examples:
      | state                                         |
      | paused by the user                            |
      | paused by Alondra for memory                  |
      | waiting for task "t-b" with wait_for_tasks    |
      | waiting for the user's answer to its question |
      | queued with no agent                          |

  Scenario: A paused task that had presented its final result ends too
    Given task "t-a" paused by the user, which presented its final result with pull request "example/repo#7" open
    When Alondra observes "example/repo#7" merged
    Then "t-a" is done with the final result it presented
    And its pause card is withdrawn

  @id:waits-for-the-last-pull-request
  Scenario: A task with several pull requests ends only when none is open
    Given task "t-a" paused by the user, with pull requests "example/repo#7" and "example/other#3" open
    When Alondra observes "example/repo#7" merged
    Then "t-a" is paused

  @id:waits-for-the-last-pull-request-2
  Scenario: A task with several pull requests ends only when none is open (2)
    Given task "t-a" paused by the user, with pull requests "example/repo#7" and "example/other#3" open
    And Alondra observes "example/repo#7" merged
    And "t-a" is paused
    When Alondra observes "example/other#3" closed without merging
    Then "t-a" is done

  @id:nothing-merged-stays
  Scenario: A task whose pull requests were all closed without merging does not end
    Given task "t-a" paused by the user, with pull request "example/repo#7" open
    When Alondra observes "example/repo#7" closed without merging
    Then "t-a" is paused

  @id:running-turn-gets-the-notice
  Scenario: A task whose agent is in a turn is only told
    Given task "t-a" whose agent is in a turn, with pull request "example/repo#7" open
    When Alondra observes "example/repo#7" merged
    Then "t-a" is running
    And its agent receives the notice that "example/repo#7" was merged

  @id:post-merge-work-keeps-it
  Scenario: A task that declared work after the merge keeps waiting for it
    Given task "t-a" waiting for task "t-b", which declared post-merge work that waits for "t-b"
    And its pull request "example/repo#7" is merged
    When Alondra observes "example/repo#7" merged again or the daemon starts
    Then "t-a" is waiting for "t-b"
    And no card is raised for "t-a"

  @id:unanswered-message-keeps-it
  Scenario: A task with a message of the user not yet answered does not end
    Given task "t-a" paused by the user, with pull request "example/repo#7" open and a message of the user not yet delivered to its agent
    When Alondra observes "example/repo#7" merged
    Then "t-a" is paused
    And no card is raised for "t-a"

  @id:unproven-checklist-asks
  Scenario: A task with points of its approved plan still unproven asks the user
    Given task "t-a" paused by the user, whose approved plan has points 2 and 3 without evidence
    When Alondra observes its only pull request "example/repo#7" merged
    Then "t-a" is not done
    And the user gets one card saying the work of "t-a" is merged and points 2 and 3 have no evidence
    And the card offers "Close the task" and "Resume the task"

  @id:unproven-checklist-answers
  Scenario Outline: The answer to the unproven checklist card
    Given the card about the unproven points of "t-a" after "example/repo#7" was merged
    When the user answers "<answer>"
    Then <outcome>

    Examples:
      | answer          | outcome                                                                             |
      | Close the task  | "t-a" is done and its worktrees are released                                        |
      | Resume the task | "t-a" is resumed and its agent receives the notice that "example/repo#7" was merged |

  @id:stored-task-ends-at-start
  Scenario: A task stored by an older version ends when the daemon starts
    Given the state stored by version 0.3.75 holds task "t-a" paused by the user, whose only pull request "example/repo#7" is merged
    When the daemon starts
    Then "t-a" is done
    And the history of "t-a" says it ended because its work was merged in "example/repo#7"

  @id:merge-observed-twice
  Scenario: A merge observed twice ends the task once
    Given task "t-a" paused by the user, with pull request "example/repo#7" open
    When Alondra observes "example/repo#7" merged twice
    Then "t-a" is done
    And its history holds exactly one end
    And its worktrees are released exactly once

  @id:no-work-no-end
  Scenario: A task with no pull request does not end, even if its branch has no commits of its own
    Given task "t-a" paused by the user, with no pull request, a branch whose tip is a commit of the base branch and the untracked file "notes.md" in its worktree
    When the daemon starts
    Then "t-a" is paused
    And its worktree is still on disk
