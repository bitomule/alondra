@spec:worktree-volume.placement
Feature: On a Mac with the worktree volume, new task worktrees are made only there
  A Mac may have a volume named "AlondraWorktrees" for task worktrees. When it does and no
  worktree folder is configured, Alondra configures the folder "worktrees" of that volume by
  itself, when the service starts and before it creates a worktree, and never falls back to the
  repository. A Mac without the volume keeps worktrees in ".claude/worktrees" of the repository.
  Worktrees that open tasks already had elsewhere move there, as "existing-worktrees" says.

  @id:volume-is-used-without-a-setting @unit
  Scenario: A Mac with the volume and no setting uses the volume
    Given no worktree folder is configured and the volume "AlondraWorktrees" exists
    When a task is launched
    Then its worktree is under the "worktrees" folder of the volume
    And that folder is saved as the configured worktree folder
    And the folder is excluded from Time Machine and Spotlight is turned off on the volume
    And the volume is still used when macOS refuses either of those two
    And "alondra doctor" says the folder was "configured automatically"

  @id:no-volume-keeps-the-repository @unit
  Scenario: A Mac without the volume keeps the repository
    Given no worktree folder is configured and no volume "AlondraWorktrees" exists
    When a task is launched in repository "repo"
    Then its worktree is under "repo/.claude/worktrees"
    And no worktree folder is saved

  @id:unusable-volume-makes-the-task-wait @unit
  Scenario: A volume that cannot be used makes the task wait
    Given no worktree folder is configured and the volume "AlondraWorktrees" exists but cannot be used
    When a task is launched in repository "repo"
    Then the task waits with reason "worktrees_unavailable"
    And no worktree is made under "repo/.claude/worktrees"

  @id:every-worktree-stays-in-the-folder @unit
  Scenario: Creating, reopening and rebuilding a worktree stay in the configured folder
    Given a configured worktree folder
    When a task's worktree is created, then reopened, then deleted and made again
    Then every path of it is under the configured folder
    And ".claude/worktrees" of the repository is never created

  @id:doctor-names-worktrees-outside-the-folder @unit
  Scenario: Doctor names the open tasks with a worktree outside the folder
    Given a configured worktree folder, open task "Inside" with its worktree in it and open task "Outside" with a subagent's worktree elsewhere
    When "alondra doctor" runs its check "Worktrees outside their folder"
    Then the check fails naming "Outside" and that worktree
    And it passes when every worktree of every open task is in the folder
    And it is not shown when no worktree folder is configured
