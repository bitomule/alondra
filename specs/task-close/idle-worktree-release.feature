@spec:task-close.idle-worktree-release
@decision:an-idle-task-keeps-no-clean-worktree
Feature: A task with no agent running holds no clean worktree
  A task stays open while it waits for the user, for another task, for room on the Mac or in the
  queue, often with no agent process running. When Alondra closes the agent process of a task that
  stays open, it removes the task's worktree folder if nothing in it is unsaved: no uncommitted or
  untracked files and every commit on a remote. The branch stays. When an agent launches for the
  task again, Alondra recreates the folder at the same path from that branch before the launch, so
  the session resumes as it was. A worktree with anything unsaved stays on disk untouched.

  @id:clean-released-when-agent-closes
  Scenario Outline: A clean worktree is removed when the task's agent process is closed
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" at commit "c2", pushed to "origin/worktree-t1", with no uncommitted or untracked files
    When <close>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And "git worktree list" of "repo" does not list it
    And branch "worktree-t1" still points at "c2"
    And the record of that worktree in "t1" reads "released while idle"
    And "t1" is still open in the same state

    Examples:
      | close                                                                  |
      | Alondra closes the resting agent process of "t1" while it waits for the user |
      | Alondra pauses "t1" for memory                                         |
      | the user pauses "t1"                                                   |
      | "t1" goes back to the queue                                            |

  @id:unsaved-kept
  Scenario Outline: A worktree with unsaved work stays as it is
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" holding <unsaved>
    When Alondra closes the agent process of "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with every file it had
    And the record of that worktree in "t1" is unchanged

    Examples:
      | unsaved                                        |
      | the modified file "src/a.rs"                   |
      | the untracked file "notes.md"                  |
      | commit "c3" that no remote has                 |

  @id:running-never-released
  Scenario: A worktree whose agent is running is never removed
    Given open task "t1" whose agent process is running in "repo/.claude/worktrees/t1" with nothing unsaved
    When the turn of that agent ends
    Then the folder "repo/.claude/worktrees/t1" exists

  @id:relaunch-recreates-and-resumes
  Scenario: The next launch recreates the folder and resumes the same session
    Given open task "t1" with session "s1" whose worktree "repo/.claude/worktrees/t1" was released while idle at commit "c2" of branch "worktree-t1"
    When an agent launches for "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at "c2"
    And the agent resumes session "s1" in that folder
    And the task records no new session
    And the user has no new card

  @id:end-after-idle-release
  Scenario: A task that ends while its worktree is released ends without a worktree to remove
    Given open task "t1" whose worktree was released while idle
    When "t1" is cancelled
    Then "t1" ends with no card about worktrees
    And the record of that worktree in "t1" ends as "removed"
