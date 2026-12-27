@spec:branch-update.delivered-pr
@decision:derived-files-take-the-base-version
@decision:branch-update-joins-the-ledger
@decision:a-branch-update-is-recorded-before-it-is-pushed
@decision:a-pull-request-is-brought-up-to-date-only-to-merge
Feature: An accepted pull request that conflicts only in derived files is brought up to date
  Alondra brings up to date by itself a pull request the user accepted that conflicts with its
  base, when every file in conflict is derived. The user decided on 2 December that an accepted
  pull request brought up to date with nothing expired is merged without asking again: what only
  came from the base needs no new look. The user decided on 11 December that a pull request
  waiting for the user's review is left as the node pushed it: it is brought up to date only to
  merge it. The project here is one Alondra's own engine still reads and declares "format = 2",
  so ledger entries both sides changed are joined, and should an entry no longer hold after the
  join, the node is woken with only that list to validate. What expires in a Probata project is
  the subject of "merge-queue.expired-suites". A conflict in any other file goes back to the node
  as before. A pull request stacked on another that is still open is not brought up to date: once
  the one below merges it is rebased onto the default branch, as `branch-update.stacked-pr` says.
  One that targets a branch other than the repository's default and stacks on nothing is left as
  before for now. Merging does not resolve a conflict of those two, so it is the node's even when
  only derived files conflict, and the user cannot accept them while they have it. The same holds
  while the task's worktree has uncommitted changes, is at another commit or is gone without Alondra
  having released it, because Alondra does not update a branch from there. What cannot be
  read is never guessed: a conflict stays the node's while GitHub does not say which branch is the
  default, an update stays as it is while the remote does not say where the branch is, and what
  GitHub said about a base the pull request no longer has is left out. Some scenario
  identifiers keep the names they had before the decision of 11 December, because identifiers
  never change.

  Background:
    Given task "t1" without stages delivered pull request 7, which targets the default branch "main", from its own clean worktree
    And the repository's "alondra.toml" has "format = 2"
    And "main" on the remote changed the ledger entry of the suite "billing/unit" that the branch changed too

  @id:accepted-merges-without-the-node @unit
  Scenario: An accepted pull request whose only conflicts are ledgers is merged at its new head without the node
    Given the user accepted the delivery and authorized its merge
    And the ledger entry on the updated branch holds the fingerprint of the suite's inputs there
    When Alondra looks at the pull request to merge it
    Then the remote branch is at a new head whose ledger entry joins the versions of "main" and of the branch
    And pull request 7 is merged at that new head
    And the node got no message and the user got no card

  @id:accepted-joined-entry-merges-without-the-node @unit
  Scenario: An accepted pull request whose own fingerprint survives the join is merged without the node
    Given the user accepted the delivery and authorized its merge
    And "main" recorded the ledger entry of the suite "billing/unit" at a fingerprint of its own
    And only the branch's version of that entry holds the fingerprint of the suite's inputs on the updated branch
    When Alondra looks at the pull request to merge it
    Then pull request 7 is merged at the new head, whose entry holds the branch's fingerprint first and then that of "main"
    And the node got no message and the user got no card

  @id:accepted-with-expired-goes-back-listing-them @unit
  Scenario: An accepted pull request with an expired entry goes back to the node naming only that entry
    Given the user accepted the delivery and authorized its merge
    And neither version of the ledger entry of the suite "billing/unit" holds the fingerprint of the suite's inputs on the updated branch
    When Alondra looks at the pull request to merge it
    Then pull request 7 is not merged
    And the node is told to validate exactly the suite "billing/unit" again and has no conflict to resolve

  @id:real-conflict-goes-back-as-before @unit
  Scenario: An accepted pull request with a conflict in a file that is not derived goes back as before
    Given the user accepted the delivery and authorized its merge
    And "main" and the branch each changed "crates/billing/src/lib.rs" in a different way
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with "main" and how to update the branch
    And the remote branch and the node's worktree stay at the head the node pushed

  @id:awaiting-review-is-brought-up-to-date @unit
  Scenario: A delivered pull request the user has not decided on is left at the head the node pushed
    Given the user has not decided on the delivery
    When Alondra reads that pull request 7 conflicts with "main"
    Then the remote branch and the node's worktree stay at the head the node pushed
    And no branch update is recorded for pull request 7
    And the node got no message
    And the user still has the delivery to decide on at that head

  @id:derived-conflict-can-be-accepted @unit
  Scenario: A delivered pull request whose only conflicts are derived files can be accepted
    Given the user has not decided on the delivery
    And GitHub says that pull request 7 conflicts with "main"
    When the user opens the delivery
    Then its merge button is pressable, and pressing it merges the pull request without the node when nothing expired in the update
    And while a file that is not derived also conflicts, the merge button stays disabled because of the conflicts

  @id:conflict-merging-would-not-resolve-is-the-nodes @unit
  Scenario: A pull request that merging would not bring up to date cannot be accepted while it conflicts
    Given pull request 7 is stacked on another task's pull request that is still open, or targets the branch "release" and carries nothing of a pull request merged into "main"
    And GitHub says that pull request 7 conflicts with its base, and only derived files conflict
    When the node presents pull request 7, or the conflict appears while the user has not decided on its delivery
    Then the presentation is refused with "pr_conflicts", and a delivery already presented goes back to the node with the conflict
    And until then its merge button is disabled because of the conflicts
    And no update is recorded and the remote branch is where the node pushed it

  @id:unusable-worktree-keeps-the-conflict @unit
  Scenario Outline: A conflict is the node's while the task's worktree cannot be used to update the branch
    Given the user has not decided on the delivery
    And GitHub says that pull request 7 conflicts with "main", and only derived files conflict
    And <worktree>
    When Alondra reads whether pull request 7 merges
    Then it keeps the conflict, and the merge button is disabled because of it
    And the remote branch and the files of the worktree stay as they were

    Examples:
      | worktree                                                                      |
      | the worktree of "t1" has the uncommitted file "notes.md"                      |
      | the worktree of "t1" is at a commit other than the head of pull request 7     |
      | the folder of the worktree of "t1" is gone and Alondra did not release it     |

  @id:unknown-default-branch-keeps-the-conflict @unit
  Scenario: A conflict is the node's while GitHub does not say which branch is the default
    Given the user has not decided on the delivery
    And GitHub says that pull request 7 conflicts with its base, and only derived files conflict
    And GitHub does not say which branch is the default of the repository
    When Alondra reads whether pull request 7 merges
    Then it keeps the conflict, and the merge button is disabled because of it

  @id:merge-answer-about-another-base-is-left-out @unit
  Scenario: What GitHub said about an earlier base is left out and the new base is asked about
    Given the user has not decided on the delivery
    And pull request 7 changes its base from "main" to "next" while Alondra is finding out whether it merges into "main"
    When that answer about "main" arrives
    Then it is not recorded for pull request 7
    And the next time Alondra looks it asks GitHub whether pull request 7 merges into "next", without waiting for the next full round

  @id:unanswered-remote-keeps-the-update @unit
  Scenario: An update is kept while the remote does not say where the branch is
    Given the user accepted the delivery and authorized its merge
    And Alondra recorded the update and pushed it, and GitHub still reports the head the node pushed
    When Alondra looks at the pull request to merge it and the remote does not answer where the branch is
    Then the update is kept and nothing is pushed again
    And pull request 7 is not merged and the node gets no message
    And once GitHub reports the updated head, pull request 7 is merged there

  @id:restart-after-the-push @unit
  Scenario: A restart between the push and Alondra recording it carries the delivery to the new head
    Given the user accepted the delivery and authorized its merge
    And Alondra recorded the update and pushed it, and the daemon stopped before recording that the branch moved
    When the daemon starts and looks at the pull request
    Then the delivery, the acceptance and the authorization are at the pushed head
    And the update is settled and pull request 7 is merged at that head

  @id:restart-before-the-push @unit
  Scenario: A restart before the push leaves nothing half done
    Given the user accepted the delivery and authorized its merge
    And Alondra recorded the update and the daemon stopped before pushing it
    When the daemon starts and looks at the pull request
    Then the update is dropped
    And the pull request is brought up to date again or goes back to the node as before

  @id:stacked-goes-back-as-before @unit
  Scenario: A pull request stacked on one still open is not brought up to date
    Given task "t1" is stacked on another task's pull request, which is still open
    And pull request 7 conflicts with the branch of that pull request
    And the user accepted the delivery and authorized its merge
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with its base
    And no update is recorded and the remote branch is where the node pushed it

  @id:other-base-goes-back-as-before @unit
  Scenario: A pull request that does not target the default branch goes back as before
    Given pull request 7 targets the branch "release" and not the default branch "main"
    And pull request 7 stacks on no other pull request
    And the user accepted the delivery and authorized its merge
    When Alondra looks at the pull request to merge it
    Then the node is told that the pull request conflicts with "release"
    And no update is recorded and the remote branch is where the node pushed it
