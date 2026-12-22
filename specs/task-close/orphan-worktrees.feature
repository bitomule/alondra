@spec:task-close.orphan-worktrees
@decision:a-worktree-no-task-holds-is-removed
Feature: A worktree no task holds is removed when nothing in it would be lost
  A subagent or an old task may leave a worktree that no task Alondra has open records, is
  launched in or is named after. At each start of the daemon and at the end of a task, Alondra
  removes such a folder under ".claude/worktrees/" of a project it knows if it is not locked,
  holds no uncommitted or untracked file, and every commit of it is in the default branch or on a
  remote. Its branch stays.

  @id:clean-orphan-removed @unit
  Scenario Outline: A clean published orphan is removed
    Given a worktree "repo/.claude/worktrees/<name>" no task holds, unlocked, clean, with every commit on a remote
    When <event>
    Then the folder does not exist
    And its branch still exists

    Examples:
      | name          | event             |
      | agent-ab12    | the daemon starts |
      | release-0-3-9 | a task ends       |

  @id:unsafe-orphan-kept @unit
  Scenario Outline: An orphan with anything to lose stays
    Given a worktree "repo/.claude/worktrees/agent-ab12" no task holds, <state>
    When the daemon starts
    Then the folder is still on disk with every file it had

    Examples:
      | state                                  |
      | holding the modified file "src/a.rs"   |
      | holding the untracked file "notes.md"  |
      | holding a commit that no remote has    |
      | locked by another program              |

  @id:outside-worktrees-folder-untouched @unit
  Scenario: A worktree outside the worktree folders is never an orphan
    Given a clean published worktree "repo/../scratch/fix" no task holds
    When the daemon starts
    Then the folder is still on disk

  @id:held-by-open-task-kept @unit
  Scenario: A second worktree an open task records is not an orphan
    Given open task "t-a" with a running agent that records the clean worktree "repo/.claude/worktrees/t-a-reopened"
    When the daemon starts
    Then the folder is still on disk
