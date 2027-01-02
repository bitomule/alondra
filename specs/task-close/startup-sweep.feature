@spec:task-close.startup-sweep
@decision:an-ended-task-keeps-only-the-worktrees-the-user-kept @bazel
Feature: The daemon's start releases what earlier ends left behind
  Each time the daemon starts it looks at every task that is done or cancelled and releases
  the worktrees it still has on disk, recorded or found as "task-close.unrecorded-worktrees"
  says, with the same rules as an end. A worktree the user chose to keep stays. The start is
  the event: nothing runs on a timer between two starts.

  @id:leftover-of-leave-is-removed
  Scenario: A worktree an older version kept after "Leave it open" is removed
    Given the state stored by version 0.3.75 holds done task "t-a" whose worktree "repo/.claude/worktrees/t-a" ended as kept by the user after its close card was answered "Leave it open"
    And the folder is on disk with nothing unsaved
    When the daemon starts
    Then the folder does not exist
    And its record ends as "removed"

  Scenario: A clean leftover worktree of a cancelled task is removed at start
    Given cancelled task "t-b" whose recorded worktree "repo/.claude/worktrees/t-b" is still on disk with nothing unsaved
    When the daemon starts
    Then the folder does not exist
    And its record ends as "removed"

  @id:kept-on-purpose-stays
  Scenario: A worktree the user kept on the unsaved work card stays
    Given cancelled task "t-a" whose unsaved work card was answered with keeping the worktree, in the state stored by version 0.3.75 or by this version
    When the daemon starts
    Then the folder is still on disk
    And no card is raised for "t-a"

  @id:unrecorded-leftover-is-found
  Scenario: A leftover worktree Alondra never recorded is found at start
    Given done task "t-a" and a worktree "other/.claude/worktrees/t-a" in project "other" that Alondra never recorded
    And it holds 1 commit on no remote
    When the daemon starts
    Then the folder is still on disk
    And the user gets one card naming "other/.claude/worktrees/t-a" with "1 commit not pushed"

  @id:unknown-folder-untouched
  Scenario: A folder named after no task Alondra has, with unsaved work, is not touched
    Given a worktree "repo/.claude/worktrees/release-0-3-30" holding the untracked file "notes.md" and no task "release-0-3-30"
    When the daemon starts
    Then the folder is still on disk

  @id:live-task-untouched
  Scenario: The worktree of a live task with unsaved work is not touched
    Given task "t-a" paused by the user, with no pull request and its worktree on disk holding the modified file "src/a.rs"
    When the daemon starts
    Then the folder is still on disk

  @id:reopened-task-keeps-it
  Scenario: A task reopened before its leftover is removed keeps its worktree
    Given done task "t-a" with a leftover worktree on disk
    And the user reopens "t-a" after the start has listed it and before it removes it
    When the start's release of "t-a" runs
    Then the folder is still on disk
    And "t-a" works in it

  @id:two-starts-act-once
  Scenario: Two starts in a row act once
    Given done task "t-a" with a clean leftover worktree and done task "t-b" with an unsaved one
    When the daemon starts, stops and starts again
    Then the leftover of "t-a" is removed once
    And the user has exactly one card about "t-b"

  @id:no-sweep-between-starts
  Scenario: Nothing is swept while the daemon runs, no task ends and the orchestrator ends no turn
    Given the daemon has started and done task "t-a" gets a leftover worktree afterwards
    When the test clock advances 24 hours with no task ending and no orchestrator turn
    Then the folder is still on disk
    And git was not asked for any worktree list in that time
