@spec:merge-queue.boundary
@decision:spec-engine/component-boundaries @bazel
Feature: What the merge queue may reach
  The merge queue decides in which order accepted pull requests enter the default branch, brings
  up to date through the branch update those that clash with it, and runs the tests that update
  expired. It reads what a commit still owes through the spec reading and runs tests as "alondra
  spec run" does. It runs commands only in the task's own worktree and pushes only to that task's
  branch; what a commit changes, and what merging two commits would leave to validate, it reads with
  git in the project's repository, where it checks out and writes no file. Results go to the ledger,
  which is outside every branch.

  @id:runs-only-in-the-task-worktree
  Scenario: A test the queue runs runs in the task's own worktree and no other branch is pushed
    Given task "t1" delivered pull request 7 from branch "refunds" in its own clean worktree
    And the user accepted it and a test expired when Alondra brought it up to date with "main"
    When Alondra runs that test and merges the pull request
    Then the test's runner ran with the task's worktree as its working directory
    And the only branch pushed is "refunds"
    And the task's worktree has nothing left to commit
