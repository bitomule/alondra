@spec:branch-update.delivered-pr
@decision:derived-files-take-the-base-version
@decision:branch-update-joins-the-ledger
@decision:a-branch-update-is-recorded-before-it-is-pushed
Feature: A delivered or accepted pull request that conflicts only in derived files is brought up to date
  Alondra brings up to date by itself a pull request already in the user's hands that conflicts
  with its base, when every file in conflict is derived, as it does when a node presents it. The
  user decided on 2 December that an accepted pull request brought up to date with nothing
  expired is merged without asking again: what only came from the base needs no new look.
  Should an entry no longer hold after the join, the node is woken with only that list to
  validate. A conflict in any other file goes back to the node as before. A pull request stacked
  on another, or that targets a branch other than the repository's default, is left as before
  for now. The project here declares "format = 2", so ledger entries both sides changed are
  joined. One update of a pull request is made at a time, whichever of Alondra's loops starts
  it; an update whose delivery changed while it was prepared is not pushed; and a push GitHub
  does not show yet is waited for, never made again nor taken for one that did not happen.

  Background:
    Given task "t1" without stages delivered pull request 7, which targets the default branch "main", from its own clean worktree
    And the repository's "alondra.toml" has "format = 2"
    And "main" on the remote changed the ledger entry of the suite "billing/unit" that the branch changed too

  @id:accepted-merges-without-the-node
  Scenario: An accepted pull request whose only conflicts are ledgers is merged at its new head without the node
    Given the user accepted the delivery and authorized its merge
    And the ledger entry on the updated branch holds the fingerprint of the suite's inputs there
    When Alondra looks at the pull request to merge it
    Then the remote branch is at a new head whose ledger entry joins the versions of "main" and of the branch
    And pull request 7 is merged at that new head
    And the node got no message and the user got no card

  @id:accepted-joined-entry-merges-without-the-node
  Scenario: An accepted pull request whose own fingerprint survives the join is merged without the node
    Given the user accepted the delivery and authorized its merge
    And "main" recorded the ledger entry of the suite "billing/unit" at a fingerprint of its own
    And only the branch's version of that entry holds the fingerprint of the suite's inputs on the updated branch
    When Alondra looks at the pull request to merge it
    Then pull request 7 is merged at the new head, whose entry holds the branch's fingerprint first and then that of "main"
    And the node got no message and the user got no card

  @id:accepted-with-expired-goes-back-listing-them
  Scenario: An accepted pull request with an expired entry goes back to the node naming only that entry
    Given the user accepted the delivery and authorized its merge
    And neither version of the ledger entry of the suite "billing/unit" holds the fingerprint of the suite's inputs on the updated branch
    When Alondra looks at the pull request to merge it
    Then pull request 7 is not merged
    And the node is told to validate exactly the suite "billing/unit" again and has no conflict to resolve

  @id:real-conflict-goes-back-as-before
  Scenario: An accepted pull request with a conflict in a file that is not derived goes back as before
    Given the user accepted the delivery and authorized its merge
    And "main" and the branch each changed "crates/billing/src/lib.rs" in a different way
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with "main" and how to update the branch
    And the remote branch and the node's worktree stay at the head the node pushed

  @id:awaiting-review-is-brought-up-to-date
  Scenario: A delivered pull request the user has not decided on is brought up to date and stays on their screen
    Given the user has not decided on the delivery
    And the ledger entry on the updated branch holds the fingerprint of the suite's inputs there
    When Alondra reads that pull request 7 conflicts with "main"
    Then the delivery targets pull request 7 at the new head of the branch
    And the node got no message
    And the user still has the delivery to decide on

  @id:restart-after-the-push
  Scenario: A restart between the push and Alondra recording it carries the delivery to the new head
    Given the user accepted the delivery and authorized its merge
    And Alondra recorded the update and pushed it, and the daemon stopped before recording that the branch moved
    When the daemon starts and looks at the pull request
    Then the delivery, the acceptance and the authorization are at the pushed head
    And the update is settled and pull request 7 is merged at that head

  @id:restart-before-the-push
  Scenario: A restart before the push leaves nothing half done
    Given the user accepted the delivery and authorized its merge
    And Alondra recorded the update and the daemon stopped before pushing it
    And the remote branch is still at the head the node pushed
    When the daemon starts and looks at the pull request
    Then the update is dropped
    And the pull request is brought up to date again or goes back to the node as before

  @id:stacked-goes-back-as-before
  Scenario: A pull request stacked on another goes back as before
    Given task "t1" is stacked on another task's pull request
    And the user accepted the delivery and authorized its merge
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with its base
    And no update is recorded and the remote branch is where the node pushed it

  @id:other-base-goes-back-as-before
  Scenario: A pull request that does not target the default branch goes back as before
    Given pull request 7 targets the branch "release" and not the default branch "main"
    And the user accepted the delivery and authorized its merge
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with "release"
    And no update is recorded and the remote branch is where the node pushed it

  @id:auto-merge-update-has-one-owner
  Scenario: A delivery Alondra merges by itself is brought up to date by the merge loop alone
    Given the request of task "t1" lets Alondra merge its work without the user's review, and the user has not accepted the delivery
    And Alondra planned and pushed an update of pull request 7 while merging it, and GitHub does not report the pushed head yet
    When Alondra looks at the delivered pull requests it brings up to date
    Then the planned update is kept, and nothing is planned or pushed again

  @id:pushed-head-github-does-not-show-yet
  Scenario: A pushed update GitHub does not report yet is waited for, not made again
    Given the user accepted the delivery and authorized its merge
    And Alondra pushed an update of pull request 7 and the remote branch is at its new head
    And GitHub still reports pull request 7 at the head the node pushed
    When Alondra looks at the pull request to merge it
    Then the update is kept planned, nothing is planned or pushed again, and the node got no message
    And once GitHub reports the new head, pull request 7 is merged at it

  @id:one-update-at-a-time
  Scenario: Only one of Alondra's loops brings a pull request up to date at a time
    Given the user has not decided on the delivery and Alondra is preparing an update of pull request 7 for it
    And the user accepts the delivery and authorizes its merge meanwhile
    When Alondra looks at the pull request to merge it while that update is still being prepared
    Then the look plans and pushes nothing for pull request 7 and does not merge it
    And the update being prepared is the only one pushed to the remote branch

  @id:delivery-changed-while-prepared
  Scenario: An update whose delivery changed while it was prepared is not pushed
    Given the user accepted the delivery and authorized its merge
    And the user asks for changes to the delivery while Alondra prepares the update of pull request 7
    When the update is ready to push
    Then nothing is recorded or pushed, and the remote branch is at the head the node pushed
    And the node gets the user's changes and no message about a conflict
