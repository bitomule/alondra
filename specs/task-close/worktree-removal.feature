@spec:task-close.worktree-removal
@decision:an-ended-task-keeps-only-the-worktrees-the-user-kept
Feature: Every end of a task releases its worktrees
  Every end of a task, delivered, cancelled or archived, removes every worktree it holds
  from disk and from git's list. A worktree with nothing unsaved is removed without asking.
  One with uncommitted files or commits on no remote goes to a single card per task, where
  the user discards the work or keeps the worktree. Only two things leave a worktree on disk: the
  user keeping it, and a lock another program put on it, for as long as that lock lasts, as
  "task-close.orphan-worktrees" says. Leaving a session open on the card of a close that failed
  keeps the session, never the worktree.

  @id:every-end-removes @unit
  Scenario Outline: Each way a task ends removes a clean worktree
    Given task "t-a" with its worktree "repo/.claude/worktrees/t-a" and nothing unsaved in it
    When <end>
    Then the folder "repo/.claude/worktrees/t-a" does not exist
    And "git worktree list" of "repo" does not list it
    And the record of that worktree in "t-a" ends as "removed"

    Examples:
      | end                                                                   |
      | the user accepts the delivery of "t-a" and its pull request is merged |
      | "t-a" ends by itself because its work is merged                       |
      | the user cancels "t-a"                                                |
      | the orchestrator cancels "t-a"                                        |
      | "t-a" ends while no agent runs for it                                 |

  @id:archive-removes-a-leftover @unit
  Scenario: Archiving a finished task removes the worktree it still has
    Given done task "t-a" whose worktree "repo/.claude/worktrees/t-a" is still on disk with nothing unsaved and was not kept by the user
    When the user archives "t-a"
    Then the folder "repo/.claude/worktrees/t-a" does not exist

  @id:unsaved-work-asks-once @unit
  Scenario: Unsaved work raises one card per task
    Given task "t-a" with worktree "repo/.claude/worktrees/t-a" holding 2 uncommitted files and worktree "other/.claude/worktrees/t-a" holding 1 commit on no remote
    When the user cancels "t-a"
    Then "t-a" is cancelled
    And both folders are still on disk
    And the user gets one card naming both worktrees with "2 uncommitted files" and "1 commit not pushed"
    And the card offers "Discard the work" and "Keep the worktrees"

  @id:unsaved-answers @unit
  Scenario Outline: The answer to the unsaved work card
    Given the card about the unsaved work of done task "t-a" in "repo/.claude/worktrees/t-a"
    When the user answers "<answer>"
    Then <outcome>

    Examples:
      | answer             | outcome                                                                                   |
      | Discard the work   | the folder does not exist and its record ends as "removed"                                |
      | Keep the worktrees | the folder is still on disk, its record ends as "kept by the user" and no card asks again |

  @id:leave-session-open-still-removes @unit
  Scenario: Leaving the session open does not keep the worktree
    Given task "t-a" whose close failed and whose close card offers "Leave it open"
    And its worktree "repo/.claude/worktrees/t-a" has nothing unsaved
    When the user answers "Leave it open"
    Then "t-a" is done
    And its session is not stopped
    And the folder "repo/.claude/worktrees/t-a" does not exist

  @id:leave-option-says-what-it-keeps @unit
  Scenario: The close card says the worktree is not kept
    Given task "t-a" whose close failed
    When its close card is shown
    Then the description of "Leave it open" says the session stays open and the task's worktrees are removed

  @id:squash-merged-branch-is-saved @unit
  Scenario: A branch merged by squash whose remote branch was deleted counts as saved
    Given task "t-a" whose worktree is on branch "worktree-t-a" at commit "c1"
    And its pull request "example/repo#7" was merged by squash with head "c1" and its remote branch deleted
    When "t-a" ends
    Then the folder of the worktree does not exist
    And no card about unsaved work is raised

  @id:ended-task-never-done-with-open-records @unit
  Scenario: A task is never done while one of its worktrees is neither removed, kept nor left locked
    Given any sequence of ends, answers, daemon restarts, and locks another program puts on and takes off the worktrees, for task "t-a" with worktrees
    When "t-a" is done or cancelled and its close has finished
    Then every worktree record of "t-a" ends as "removed" or "kept by the user", or has an open unsaved work card, or ends as "left locked" because another program had the worktree locked the last time Alondra went to release it
    And every worktree another program has locked is still on disk
