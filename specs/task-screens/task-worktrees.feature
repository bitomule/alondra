@spec:task-screens.task-worktrees @bazel
Feature: The worktrees a live task holds are listed on its row
  A tool that cleans up worktrees must know which ones a live task still uses, so each task row
  carries the folders of the worktrees its task holds and has not ended, in `alondra status --json`
  as in the task list. A task that is paused or waits for room, for another task or for the user
  is live, so its row lists them too. A task that has ended lists none.

  @id:every-origin
  Scenario: A live task lists its worktrees whatever made them
    Given a running task with an open worktree made for it
    And an open worktree inherited from an earlier node
    And an open worktree made by a subagent
    And an open worktree entered by its node
    When the task list is shown
    Then the row of the task lists the four folders

  @id:paused-or-waiting-task
  Scenario: A paused task and a waiting task still list their worktrees
    Given a task paused by the user with an open worktree
    And a task that waits for another task with an open worktree
    And a task that waits for the user to answer a question with an open worktree
    And a task that waits for a free slot with an open worktree
    When the task list is shown
    Then the row of each task lists its folder

  @id:ended-worktree-not-listed
  Scenario: A worktree that has ended is not listed
    Given a running task with an open worktree and a worktree that was removed
    When the task list is shown
    Then the row of the task lists only the open worktree

  @id:ended-task-lists-none
  Scenario: A task that has ended lists no worktree
    Given a done task whose record still holds an open worktree
    When the task list is shown
    Then the row of the task lists no folder

  @id:status-json-carries-them
  Scenario: The machine-readable status carries them
    Given a live task with an open worktree
    When `alondra status --json` is read
    Then the task entry has "worktrees" with the folder
