@spec:branch-update.combined-read
@decision:a-merge-reads-the-combined-ledger
Feature: An accepted pull request whose base moved is merged only if its combination with the base reads as validated
  CI validates a pull request combined with its base as the base was when CI ran. When the base
  moves on afterwards without a conflict, the merge can still leave the base with something the
  spec engine refuses: a ledger entry can only expire there when both sides changed its inputs,
  and then both recorded it and git reports a conflict, but rules that cross files, such as a
  spec citing a decision the other side deleted, break without one. Before it merges an accepted
  pull request whose head does not contain the tip of its base, Alondra builds the combination of
  that head with that tip in the task's own worktree, without pushing it or moving any branch, and
  reads it with the spec engine. The user decided on 9 December that, when it reads as validated,
  the pull request is merged as it is: its branch is not touched, CI does not run again and nobody
  is asked anything. When the combination adds something to validate, or the specs do not load
  there, the branch is brought up to date with the base following the user's setting to update a
  branch with its base, and the node is told only that. What the base's tip already lists to
  validate is the base's own debt and never holds a pull request back. A conflict still goes the
  way it goes today, and so does a combination git reports in conflict when GitHub reported none:
  GitHub's own merge decides it. A repository without specs, a pull request stacked on another, one
  that targets a branch other than the repository's default, or one whose task has no worktree of
  its own is merged as before. A reading that keeps failing is never a silent wait: after the
  wait the merge loop already gives GitHub's failures, the user gets one card, withdrawn once a
  reading works. The seconds between the last reading of the base and GitHub's merge are out of
  scope: a pull request another merge enters in that window is not read again.

  Background:
    Given task "t1" without stages delivered pull request 7, which targets the default branch "main", from its own clean worktree
    And the repository's "alondra.toml" turns specs on
    And the spec engine listed nothing to validate on the head the node pushed
    And the user accepted the delivery and authorized its merge
    And pull request 7 has no conflict with "main" and its checks passed

  @id:combination-holds-merges-at-the-head
  Scenario: A pull request whose combination with the moved base reads as validated is merged at the head the node pushed
    Given "main" moved to a commit the head of pull request 7 does not contain, changing only files no suite of "billing" reads
    When Alondra looks at pull request 7 to merge it
    Then the combination of the head with the tip of "main" was read once and listed nothing to validate
    And pull request 7 is merged at the head the node pushed
    And the remote branch of pull request 7 was never pushed to
    And the node got no message and the user got no card

  @id:combination-breaks-a-rule-goes-back
  Scenario: A pull request whose combination breaks a rule of the specs goes back to the node naming it
    Given pull request 7 adds "specs/billing/late.feature", which cites the decision "refund-what-is-left"
    And "main" moved to a commit that deleted "docs/decisions/refund-what-is-left.md", and no file conflicts
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the remote branch is at a new head that holds the tip of "main", made following the user's setting to update a branch with its base
    And the node is told that the specs do not load on that head, naming "specs/billing/late.feature" and "refund-what-is-left", and that it has no conflict to resolve

  @id:base-debt-does-not-hold-back
  Scenario: What the tip of the base already lists to validate does not hold the pull request back
    Given "main" moved to a commit on which the spec engine lists the suite "shipping/unit" to validate
    And the combination of the head of pull request 7 with that tip lists exactly the suite "shipping/unit"
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And the node got no message

  @id:head-holds-the-base-is-not-read
  Scenario: A pull request whose head already contains the tip of its base is merged without reading a combination
    Given the head of pull request 7 contains the tip of "main"
    When Alondra looks at pull request 7 to merge it
    Then no combination was read
    And pull request 7 is merged at the head the node pushed

  @id:repository-without-specs-merges-as-before
  Scenario: A pull request of a repository without specs is merged as before
    Given the repository has no "alondra.toml"
    And "main" moved to a commit the head of pull request 7 does not contain
    When Alondra looks at pull request 7 to merge it
    Then no combination was read
    And pull request 7 is merged at the head the node pushed

  @id:stacked-merges-as-before
  Scenario: A pull request stacked on another is merged as before
    Given task "t1" is stacked on another task's pull request
    And the base of pull request 7 moved to a commit its head does not contain
    When Alondra looks at pull request 7 to merge it
    Then no combination was read
    And pull request 7 is merged at the head the node pushed

  @id:one-reading-per-head-and-tip
  Scenario: Looking again at the same head and the same tip reads the combination once
    Given "main" moved to a commit the head of pull request 7 does not contain
    And GitHub refuses the first 4 merges of pull request 7 for a reason Alondra retries
    When Alondra looks at pull request 7 to merge it 5 times while "main" stays at the same tip
    Then the combination of the head with the tip of "main" was read exactly once
    And pull request 7 is merged at the head the node pushed at the 5th look

  @id:new-tip-is-read-again
  Scenario: A base that moves again before the merge is read again with its new tip
    Given the combination of the head of pull request 7 with the tip "a1" of "main" was read and listed nothing to validate
    And GitHub refused that merge for a reason Alondra retries
    And "main" then moved to the tip "b2"
    When Alondra looks at pull request 7 to merge it again
    Then the combination of the head with "b2" was read before the merge
    And pull request 7 is merged at the head the node pushed once that reading listed nothing to validate

  @id:unfetchable-base-is-not-merged
  Scenario: A base Alondra cannot fetch leaves the pull request unmerged at that look
    Given "main" moved to a commit the head of pull request 7 does not contain
    And fetching "main" into the task's worktree fails
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and the node got no message
    And the next look fetches "main" and reads the combination again

  @id:failing-reading-raises-one-card
  Scenario: A combination Alondra keeps failing to read raises one card for the user and withdraws it once a reading works
    Given "main" moved to a commit the head of pull request 7 does not contain
    And fetching "main" into the task's worktree fails at every look
    When Alondra has looked at pull request 7 to merge it 3 times
    Then pull request 7 is not merged
    And the user has one card for task "t1" saying Alondra can't merge pull request 7 because it could not read it combined with "main", with the last error
    And the node got no message
    When fetching "main" works again and Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And the card is withdrawn

  @id:conflicted-combination-goes-to-github
  Scenario: A combination git reports in conflict when GitHub reported none goes on to GitHub's merge
    Given "main" moved to a commit the head of pull request 7 does not contain
    And git reports the combination of that head with the tip of "main" in conflict
    When Alondra looks at pull request 7 to merge it
    Then Alondra asks GitHub to merge pull request 7 at the head the node pushed
    And the branch of pull request 7 was never pushed to

  @id:no-own-worktree-merges-as-before
  Scenario: A pull request whose task has no worktree of its own is merged as before
    Given task "t1" has no worktree of its own
    And "main" moved to a commit the head of pull request 7 does not contain
    When Alondra looks at pull request 7 to merge it
    Then no combination was read
    And pull request 7 is merged at the head the node pushed

  @id:updated-head-owing-nothing-merges-there
  Scenario: A pull request whose updated head owes nothing is merged there without a message
    Given "main" moved to a commit whose combination with the head of pull request 7 lists the suite "billing/unit" to validate
    And the head Alondra brings the branch up to date to lists nothing to validate
    When Alondra looks at pull request 7 to merge it until it settles
    Then pull request 7 is merged at that updated head
    And the node got no message

  @id:restart-reads-once-more
  Scenario: A restart costs one more reading and nothing else
    Given the combination of the head of pull request 7 with the tip of "main" was read and GitHub refused that merge for a reason Alondra retries
    And the daemon restarted
    When Alondra looks at pull request 7 to merge it
    Then the combination was read once more
    And pull request 7 is merged at the head the node pushed

  @id:two-independent-validated-changes
  Scenario: Two validated pull requests that change unrelated components leave the base validated
    Given task "t2" delivered pull request 8 from its own worktree, validated on the same "main" as pull request 7
    And pull request 7 changes only "billing" and pull request 8 changes only "shipping", with no file in common
    And the user accepted both and authorized both merges
    When Alondra merges pull request 7 and then looks at pull request 8 to merge it
    Then both pull requests are merged at the heads their nodes pushed
    And the spec engine lists nothing to validate on "main" after both merges

  @id:second-change-breaks-the-first
  Scenario: The second of two validated pull requests goes back when its combination with the first breaks a rule
    Given task "t2" delivered pull request 8 from its own worktree, validated on the same "main" as pull request 7
    And pull request 7 deletes "docs/decisions/refund-what-is-left.md" and pull request 8 adds "specs/billing/late.feature", which cites it, with no file in common
    And the user accepted both and authorized both merges
    When Alondra merges pull request 7 and then looks at pull request 8 to merge it
    Then pull request 7 is merged at the head its node pushed and the spec engine lists nothing to validate on "main"
    And pull request 8 is not merged
    And the node of "t2" is told that the specs do not load on its updated head, naming "specs/billing/late.feature" and "refund-what-is-left"

  @id:later-settled-update-names-only-what-it-added
  Scenario: An update GitHub reports on a later look hands back only what the combination added
    Given "main" moved to a commit on which the spec engine lists the suite "shipping/unit" to validate
    And the combination of the head of pull request 7 with that tip lists the suites "billing/unit" and "shipping/unit"
    And Alondra brought the branch up to date, and GitHub did not report the pushed head at that look
    And the updated head lists the suites "billing/unit" and "shipping/unit" to validate
    When GitHub reports the pushed head and Alondra looks at pull request 7 to merge it again, before or after a restart
    Then pull request 7 is not merged
    And the node is told to validate exactly the suite "billing/unit" again

  @id:failing-update-counts-toward-the-card
  Scenario: An update Alondra keeps failing to make raises the same card and hands nothing back
    Given "main" moved to a commit whose combination with the head of pull request 7 lists the suite "billing/unit" to validate
    And fetching "main" or pushing the updated branch fails every time Alondra brings the branch up to date
    When Alondra has looked at pull request 7 to merge it 3 times
    Then pull request 7 is not merged and the node got no message
    And the user has one card for task "t1" saying Alondra can't merge pull request 7 because it could not read it combined with "main", with the last error
    When bringing the branch up to date works again and the updated head lists nothing to validate
    Then pull request 7 is merged at the updated head
    And the card is withdrawn

  @id:unpushed-update-is-read-again
  Scenario: An update Alondra planned from the combination but never pushed is read again before another one
    Given "main" moved to a commit on which the spec engine lists the suite "shipping/unit" to validate
    And Alondra planned an update of pull request 7 from its combination with that tip, which added the suite "billing/unit", and the daemon stopped before pushing it
    When the daemon starts and Alondra looks at pull request 7 to merge it
    Then that update is dropped and nothing is pushed at that look
    And the next look reads the combination with the tip of "main" again before bringing the branch up to date
    And if the updated head lists the suites "billing/unit" and "shipping/unit", the node is told to validate exactly the suite "billing/unit" again
