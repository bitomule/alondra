@spec:merge-queue.boundary
@decision:component-boundaries
Feature: What the merge queue may reach
  The merge queue decides in which order accepted pull requests enter the default branch, brings
  each one up to date through the branch update, and runs the suites that update expired. It runs
  commands and git only in the task's own worktree and pushes only to that task's branch.

  @id:depends-on-branch-update-and-spec-engine @boundary:dependencies
  Scenario: The components it depends on are the branch update and the spec engine
    Given the boundary of "merge-queue"
    When the components it depends on are listed
    Then they are exactly "branch-update" and "spec-engine"

  @id:runs-only-in-the-task-worktree
  Scenario: A suite the queue runs runs in the task's own worktree and pushes to its own branch
    Given task "t1" delivered pull request 7 from branch "refunds" in its own clean worktree
    And the user accepted it and a suite expired when Alondra brought it up to date with "main"
    When Alondra runs that suite and records it
    Then the suite's command ran with the task's worktree as its working directory
    And the only branch pushed is "refunds"
