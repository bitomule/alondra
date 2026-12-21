@spec:task-close.orphan-worktrees
@decision:only-an-ended-tasks-worktree-is-removed
Feature: Only a worktree an ended task owned is removed, and one no task recorded is listed
  At each start of the daemon and at the end of a task, Alondra removes a worktree that a done or
  cancelled task recorded as its own when it is not locked, holds no uncommitted or untracked file
  and every commit of it is in the default branch or on a remote. Its branch stays. A worktree no
  task ever recorded is never removed, however clean: a release, a manual session or another tool
  may be using it. "alondra doctor" lists it with its path so the user can decide.

  @id:ended-task-worktree-removed @unit
  Scenario Outline: A clean published worktree of an ended task is removed
    Given task "t-old" that is <end> and recorded the worktree "repo/.claude/worktrees/t-old", unlocked, clean, with every commit on a remote
    When <event>
    Then the folder does not exist
    And its branch still exists

    Examples:
      | end       | event             |
      | done      | the daemon starts |
      | cancelled | a task ends       |

  @id:unrecorded-worktree-kept-and-listed @unit
  Scenario Outline: A worktree no task recorded stays and is listed
    Given the worktree <path>, unlocked, clean, with every commit on a remote, that no task ever recorded
    When a task ends and then the daemon starts
    Then the folder is still on disk with every file it had
    And "alondra doctor" lists <path> as a worktree no task recorded

    Examples:
      | path                                             |
      | "repo/.claude/worktrees/release-0-3-102"         |
      | "repo/.claude/worktrees/agent-ab12"              |
      | the folder "release-0-3-102" on the worktrees volume |

  @id:unsafe-worktree-kept @unit
  Scenario Outline: A worktree of an ended task with anything to lose stays
    Given done task "t-old" that recorded the worktree "repo/.claude/worktrees/t-old", <state>
    When the daemon starts
    Then the folder is still on disk with every file it had

    Examples:
      | state                                  |
      | holding the modified file "src/a.rs"   |
      | holding the untracked file "notes.md"  |
      | holding a commit that no remote has    |
      | locked by another program              |

  @id:outside-worktrees-folder-untouched @unit
  Scenario: A worktree outside the worktree folders is never removed
    Given a clean published worktree "repo/../scratch/fix" no task holds
    When the daemon starts
    Then the folder is still on disk

  @id:held-by-open-task-kept @unit
  Scenario: A second worktree an open task records is kept
    Given open task "t-a" with a running agent that records the clean worktree "repo/.claude/worktrees/t-a-reopened"
    When the daemon starts
    Then the folder is still on disk
