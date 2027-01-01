@spec:task-close.open-task-lock
@decision:session-recovery/a-session-is-resumed-only-when-it-can-open @bazel
Feature: The folder of an open task is locked against removal
  While a task is open its worktree is locked in git with the reason "Alondra task <id> is open".
  git then refuses "git worktree remove", even with "--force", and "git worktree prune" keeps its
  record, so a cleanup tool cannot take the folder from under a running or paused task. Every
  end of the task that removes the worktree unlocks it first. A worktree the user keeps after the
  task ends is unlocked, because it is the user's from then on. Deleting the folder by other means
  (rm) is not prevented: the launch check recreates it.

  @id:new-worktree-locked
  Scenario: A worktree made for a task is locked while the task is open
    When task "t-a" gets its worktree "repo/.claude/worktrees/t-a"
    Then "git worktree list --porcelain" of "repo" shows it with "locked Alondra task t-a is open"

  @id:lock-refuses-forced-remove
  Scenario: A locked worktree refuses a forced removal
    Given open task "t-a" with its locked worktree "repo/.claude/worktrees/t-a"
    When "git worktree remove --force repo/.claude/worktrees/t-a" runs
    Then git refuses it and the folder "repo/.claude/worktrees/t-a" still exists

  Scenario: Pruning keeps the record of a locked worktree whose folder is gone
    Given open task "t-a" whose locked worktree folder "repo/.claude/worktrees/t-a" was deleted
    When "git worktree prune" runs in "repo"
    Then "git worktree list" of "repo" still lists "repo/.claude/worktrees/t-a"

  @id:existing-worktrees-locked
  Scenario: Worktrees of tasks already open when the update arrives are locked when the daemon starts
    Given open task "t-a" whose worktree was made by the previous version and is not locked
    When the daemon starts
    Then the worktree of "t-a" is locked with "Alondra task t-a is open"

  @id:recreated-worktree-locked
  Scenario: A recreated worktree is locked again, even when git still kept its locked record
    Given open task "t-a" whose locked worktree folder was deleted while git kept its record
    When a host launches for "t-a"
    Then the folder is recreated and locked with "Alondra task t-a is open"

  @id:end-unlocks-and-removes
  Scenario Outline: Each way a task ends unlocks its worktree and removes it
    Given task "t-a" with its locked worktree and nothing unsaved in it
    When <end>
    Then the folder "repo/.claude/worktrees/t-a" does not exist and "git worktree list" of "repo" does not list it

    Examples:
      | end                                                                   |
      | the user accepts the delivery of "t-a" and its pull request is merged |
      | the user cancels "t-a"                                                |
      | "t-a" ends by itself because its work is merged                       |

  @id:kept-worktree-unlocked
  Scenario: A worktree the user keeps after the task ends is unlocked
    When task "t-a" ended and the user kept its worktree with unsaved work
    Then the worktree is still on disk and "git worktree list --porcelain" shows it without "locked"
