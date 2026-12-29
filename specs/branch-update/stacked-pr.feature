@spec:branch-update.stacked-pr
@decision:a-merged-stack-is-rebased-onto-the-default-branch
@decision:a-branch-update-is-recorded-before-it-is-pushed @bazel
Feature: A stacked pull request is rebased onto the default branch once the one below merges
  Once the pull request at the bottom of a stack is squash-merged, the next one still carries
  the commits of the one below, which the default branch now holds as a single new commit.
  Alondra replays only the next pull request's own commits onto the new tip of the default
  branch, pushes them with a lease on the head it read, sets its base to the default branch and
  merges it when its turn comes. The node is not woken and the user is not asked again. Only a
  conflict in a file that is not derived goes back to the node, as for any other pull request.
  This holds for pull requests of one task stacked on each other and for a task stacked on
  another task's pull request.

  Background:
    Given task "t1" delivered pull requests 2 and 3 in "owner/lib", allowed to merge with squash
    And pull request 2 targets "main" and pull request 3 targets the branch of pull request 2
    And the user accepted both deliveries

  @id:restacked-and-merged
  Scenario: The next pull request is rebased onto main without the commits of the one below and merged
    When pull request 2 is squash-merged into "main" as commit "S"
    And Alondra looks at pull request 3 to merge it
    Then the branch of pull request 3 is at a new head whose history from "S" holds only the commits of pull request 3
    And pull request 3 targets "main"
    And pull request 3 is merged at that new head
    And the node got no message and the user got no new card

  @id:stacked-task-restacked
  Scenario: A task stacked on another task's pull request is rebased the same way
    Given task "t2" is stacked on pull request 2 of "t1" at its head "H2" and delivered pull request 7 on its branch
    And the user accepted the delivery of "t2"
    When pull request 2 is squash-merged into "main" at head "H2"
    And Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 holds only its own commits on top of the new tip of "main"
    And pull request 7 is merged at that new head

  @id:long-train-one-push-each
  Scenario: A train of nine accepted pull requests merges in order with one push each
    Given task "t1" delivered pull requests 2 to 10, each on the branch of the one before, all accepted
    When Alondra merges the train
    Then the pull requests are merged in the order 2, 3, 4, 5, 6, 7, 8, 9, 10
    And each of them is merged once and each of 3 to 10 is pushed once
    And the node got no message

  @id:real-conflict-goes-back
  Scenario: A conflict in a file that is not derived goes back to the node
    Given "main" also changed "src/lib.rs" in a way that conflicts with a commit of pull request 3
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then the node is told that pull request 3 conflicts with "main" in "src/lib.rs" and how to update the branch
    And the remote branch of pull request 3 is where the node pushed it

  @id:expired-entry-goes-back-naming-it
  Scenario: A ledger entry that no longer holds after the rebase goes back naming only it
    Given the ledger entry of the suite "lib/unit" on the rebased branch does not hold the fingerprint of its inputs there
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then pull request 3 is not merged
    And the node is told to validate exactly the suite "lib/unit" again and has no conflict to resolve

  @id:awaiting-review-is-restacked
  Scenario: A stacked pull request the user has not decided on is rebased and stays on their screen
    Given the user has not decided on pull request 3
    When pull request 2 is squash-merged into "main"
    Then the delivery targets pull request 3 at its rebased head, which targets "main"
    And the user still has pull request 3 to decide on

  @id:restart-after-the-push
  Scenario: A restart between the push and Alondra recording it merges once at the pushed head
    Given pull request 2 was squash-merged and Alondra recorded and pushed the rebase of pull request 3
    And the daemon stopped before recording that the branch moved
    When the daemon starts and looks at pull request 3
    Then the delivery and the acceptance are at the pushed head
    And pull request 3 is merged once at that head

  @unit
  Scenario: A rebased pull request that Probata reads is read in its own worktree moved to the rebased head
    Given Probata reads the specs of "owner/lib" and every check holds a valid result, shared with "origin", at the rebased head
    And the task's worktree of pull request 3 is clean at the head the node pushed
    And the main checkout and the task's other worktrees are at other commits
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then the worktree of pull request 3 is clean at the rebased head and on the same branch as before
    And what the ledger lacks at the rebased head is read in that worktree
    And the main checkout and the task's other worktrees are at the commits they were at
    And pull request 3 is merged at the rebased head and the node got no message

  @unit
  Scenario: A worktree with uncommitted changes keeps them when its pull request is rebased
    Given Probata reads the specs of "owner/lib"
    And the task's worktree of pull request 3 is at the head the node pushed, with an uncommitted change in "README.md"
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then that worktree is at the commit it was at and "README.md" holds the uncommitted change
    And pull request 3 stays open and the node is told that "README.md" is not committed in the worktree

  @unit
  Scenario: A worktree with commits after the pull request's head stays at them when it is rebased
    Given the task's worktree of pull request 3 is at a commit the node made after the head it pushed
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then that worktree and its branch are at the commit the node made

  @unit
  Scenario: A restart after the push still reads the rebased head in the worktree moved to it
    Given Alondra pushed the rebase of pull request 3 and the daemon stopped before it moved the task's worktree
    And the task's worktree of pull request 3 is clean at the head the node pushed
    When the daemon starts and looks at pull request 3
    Then the worktree of pull request 3 is moved to the rebased head before what the ledger lacks there is read
    And nothing is pushed again
