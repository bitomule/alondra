@spec:task-close.idle-worktree-release
@decision:an-idle-task-keeps-no-clean-worktree
Feature: A task with no node to work holds no worktree without work of its own
  A task's worktree is made when the task gets a node to work, never when it is created or while
  it waits in the queue for a free slot. When a task goes back to waiting with its agent process
  stopped (a pause by the user, a pause by Alondra) and its worktree holds no work of its own (no
  commit over the default branch of its remote, no uncommitted or untracked file), Alondra removes
  the worktree folder and keeps its branch. When the task gets a node again, Alondra makes the
  folder again at the same path from that branch before the agent starts, so the session resumes
  as it was. A worktree with work of its own stays on disk untouched: no work is ever lost. Each
  start of the daemon also removes the worktrees, without work of their own, of open tasks that
  never started, and says in its log how many it removed and how much space that freed.

  @id:made-when-node-starts
  Scenario: A launch with no free slot makes no worktree until the task is admitted
    Given open task "t1" that never started and has no worktree
    And no slot is free
    When the orchestrator launches "t1"
    Then "t1" waits in the queue
    And the folder "repo/.claude/worktrees/t1" does not exist
    And "t1" records no worktree
    When a slot frees and "t1" is admitted
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at the tip of "origin/main"
    And the node of "t1" starts in that folder

  @id:failed-start-keeps-no-worktree
  Scenario Outline: A start that fails after its worktree was made leaves no worktree behind
    Given open task "t1" that never started and has no worktree
    When "t1" is admitted and <failure>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And the record of that worktree in "t1" reads "released while idle"
    And "t1" is still open and never started

    Examples:
      | failure                                  |
      | no Agent SDK host is available           |
      | the host of its node fails to start      |

  @id:clean-released-when-back-in-queue
  Scenario Outline: A worktree without work of its own is removed when the task stops to wait
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" on branch "worktree-t1" at the tip of "origin/main", with no uncommitted or untracked files
    When <stop>
    Then the folder "repo/.claude/worktrees/t1" does not exist
    And "git worktree list" of "repo" does not list it
    And branch "worktree-t1" still exists
    And the record of that worktree in "t1" reads "released while idle"
    And "t1" is still open in the same state

    Examples:
      | stop                                  |
      | the user pauses "t1"                  |
      | Alondra pauses "t1" for memory        |

  @id:own-work-kept
  Scenario Outline: A worktree with work of its own stays as it is
    Given open task "t1" with its worktree "repo/.claude/worktrees/t1" holding <work>
    When the user pauses "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with every file it had
    And the record of that worktree in "t1" is unchanged

    Examples:
      | work                                                          |
      | the modified file "src/a.rs"                                  |
      | the untracked file "notes.md"                                 |
      | commit "c3" over "origin/main" that no remote has             |
      | commit "c3" over "origin/main" pushed to "origin/worktree-t1" |

  @id:running-never-released
  Scenario: A worktree whose agent is running is never removed
    Given open task "t1" whose agent process is running in "repo/.claude/worktrees/t1" with no work of its own
    When the turn of that agent ends
    Then the folder "repo/.claude/worktrees/t1" exists

  @id:relaunch-recreates-and-resumes
  Scenario: The task's next turn recreates the folder and resumes the same session
    Given open task "t1" with session "s1" paused by the user, whose worktree "repo/.claude/worktrees/t1" was released while idle with branch "worktree-t1" at commit "c2"
    When the user resumes "t1"
    Then the folder "repo/.claude/worktrees/t1" exists with branch "worktree-t1" checked out at "c2" before its agent starts
    And the agent resumes session "s1" in that folder
    And the task records no new session
    And the user has no new card

  @id:end-after-idle-release
  Scenario: A task that ends while its worktree is released ends without a worktree to remove
    Given open task "t1" whose worktree was released while idle
    When "t1" is cancelled
    Then "t1" ends with no card about worktrees
    And the record of that worktree in "t1" ends as "removed"

  @id:never-started-released-at-start
  Scenario: The daemon's start removes the clean worktrees of tasks that never started, once
    Given open task "t1" that never started, with a worktree of 950 MB with no work of its own
    And open task "t2" that never started, with a worktree holding the untracked file "notes.md"
    And open task "t3" paused by the user after it started, with a worktree with no work of its own
    When the daemon starts
    Then the folder of "t1" does not exist and its record reads "released while idle"
    And the folders of "t2" and "t3" exist with every file they had
    And the daemon's log has the line "released the worktrees of 1 task that never started: 950 MB freed"
    When the daemon starts again
    Then no folder is removed
    And the daemon's log has no new line about tasks that never started

  @id:launching-task-kept-at-start
  Scenario: The start never removes the worktree of a task being launched
    Given open task "t1" that never started, with a worktree with no work of its own
    And the launch of "t1" is under way
    When the daemon's start removes the worktrees of tasks that never started
    Then the folder of "t1" exists
    And the node of "t1" starts in it
