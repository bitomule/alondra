@spec:branch-update.stacked-pr
@decision:a-merged-stack-is-rebased-onto-the-default-branch
@decision:a-branch-update-is-recorded-before-it-is-pushed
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

  @id:restacked-and-merged @unit
  Scenario: The next pull request is rebased onto main without the commits of the one below and merged
    When pull request 2 is squash-merged into "main" as commit "S"
    And Alondra looks at pull request 3 to merge it
    Then the branch of pull request 3 is at a new head whose history from "S" holds only the commits of pull request 3
    And pull request 3 targets "main"
    And pull request 3 is merged at that new head
    And the node got no message and the user got no new card

  @id:stacked-task-restacked @unit
  Scenario: A task stacked on another task's pull request is rebased the same way
    Given task "t2" is stacked on pull request 2 of "t1" at its head "H2" and delivered pull request 7 on its branch
    And the user accepted the delivery of "t2"
    When pull request 2 is squash-merged into "main" at head "H2"
    And Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 holds only its own commits on top of the new tip of "main"
    And pull request 7 is merged at that new head

  @id:long-train-one-push-each @unit
  Scenario: A train of nine accepted pull requests merges in order with one push each
    Given task "t1" delivered pull requests 2 to 10, each on the branch of the one before, all accepted
    When Alondra merges the train
    Then the pull requests are merged in the order 2, 3, 4, 5, 6, 7, 8, 9, 10
    And each of them is merged once and each of 3 to 10 is pushed once
    And the node got no message

  @id:real-conflict-goes-back @unit
  Scenario: A conflict in a file that is not derived goes back to the node
    Given "main" also changed "src/lib.rs" in a way that conflicts with a commit of pull request 3
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then the node is told that pull request 3 conflicts with "main" in "src/lib.rs" and how to update the branch
    And the remote branch of pull request 3 is where the node pushed it

  @id:expired-entry-goes-back-naming-it @unit
  Scenario: A ledger entry that no longer holds after the rebase goes back naming only it
    Given the ledger entry of the suite "lib/unit" on the rebased branch does not hold the fingerprint of its inputs there
    When pull request 2 is squash-merged into "main"
    And Alondra looks at pull request 3 to merge it
    Then pull request 3 is not merged
    And the node is told to validate exactly the suite "lib/unit" again and has no conflict to resolve

  @id:awaiting-review-is-restacked @unit
  Scenario: A stacked pull request the user has not decided on is rebased and stays on their screen
    Given the user has not decided on pull request 3
    When pull request 2 is squash-merged into "main"
    Then the delivery targets pull request 3 at its rebased head, which targets "main"
    And the user still has pull request 3 to decide on

  @id:restart-after-the-push @unit
  Scenario: A restart between the push and Alondra recording it merges once at the pushed head
    Given pull request 2 was squash-merged and Alondra recorded and pushed the rebase of pull request 3
    And the daemon stopped before recording that the branch moved
    When the daemon starts and looks at pull request 3
    Then the delivery and the acceptance are at the pushed head
    And pull request 3 is merged once at that head
