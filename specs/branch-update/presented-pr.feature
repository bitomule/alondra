@spec:branch-update.presented-pr
@decision:a-pull-request-is-brought-up-to-date-only-to-merge @bazel
Feature: A presented pull request is delivered without being brought up to date
  The user decided on 11 December 2026 that Alondra brings a pull request up to date with its
  base only when it is about to merge it. A node that presents a pull request whose only
  conflicts with its base are derived files, or that is only behind its base, delivers it at the
  head it pushed: that head is what was validated, and the merge queue brings it up to date once,
  after the user accepts it. When the merge queue sends a pull request back for a judgment after
  bringing it up to date, the node records only the judgments it was told. In a Probata project
  they go to the ledger, outside the branch, so the node presents at the very head the queue
  made: it is delivered when nothing else is left there, and is told what is left otherwise. A
  conflict in any other file is refused as before and the branch is left as the node pushed it.
  So is any conflict that merging would not resolve, also when only derived files conflict,
  because the merge queue does not bring that pull request up to date: one stacked on another
  still open, or one that targets a branch other than the default and carries nothing that merged
  into it. "branch-update.delivered-pr" says the same of a delivery the user has not decided on.
  Some scenario identifiers keep the names they had before this decision, because identifiers
  never change.

  Background:
    Given a project whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And the ".gitattributes" of "main" holds the line ".checks/records/** alondra-derived"
    And task "t1" without stages pushed branch "refunds" from its clean worktree and registered it as pull request 7
    And every check holds a valid result, shared with "origin", at the head the node pushed

  @id:only-ledgers-brought-up-to-date
  Scenario: A presentation whose pull request conflicts only in derived files is delivered at the pushed head
    Given "main" on the remote and "refunds" each changed ".checks/records/build" in a different way
    When the node presents pull request 7 as its final result
    Then the task is for the user's review with pull request 7 at the head the node pushed
    And the remote "refunds" and the node's worktree are at the head the node pushed
    And no branch update is recorded for pull request 7

  @id:behind-delivered-as-is
  Scenario: A presentation whose pull request is only behind its base is delivered at the pushed head
    Given "main" on the remote gained a commit that conflicts with nothing in "refunds"
    When the node presents pull request 7 as its final result
    Then the task is for the user's review with pull request 7 at the head the node pushed
    And no branch update is recorded for pull request 7

  @id:conflict-merging-would-not-resolve-refused
  Scenario Outline: A conflict that merging would not resolve is refused although only derived files conflict
    Given pull request 7 <place>
    And its base on the remote and "refunds" each changed ".checks/records/build" in a different way
    When the node presents pull request 7 as its final result
    Then the presentation is refused with "pr_conflicts"
    And the remote "refunds" is at the head the node pushed and no branch update is recorded for pull request 7

    Examples:
      | place                                                                                   |
      | is stacked on another task's pull request, which is still open                          |
      | targets the branch "release" and carries nothing of a pull request merged into "main"   |

  @id:presenting-again-is-delivered
  Scenario: Presenting again after recording the judgment the merge queue asked for is delivered
    Given the merge queue brought pull request 7 up to date with "main" at head "Q" and sent it back to the node to judge "billing/refund-in-part [agent]" again
    And the node recorded only that judgment as "met", shared with "origin", and committed nothing
    When the node presents pull request 7 at "Q" as its final result
    Then the task is for the user's review with pull request 7 at "Q"

  @id:recorded-judgment-with-more-listed-refused
  Scenario: Presenting after the asked judgment is refused while anything else is left
    Given the merge queue brought pull request 7 up to date with "main" at head "Q" and sent it back to the node to judge "billing/refund-in-part [agent]" again
    And the node recorded only that judgment as "met", shared with "origin"
    And the test of "billing/refund-in-part [unit]" then failed in another clone at its fingerprint on "Q", which took its pass out of "origin"
    When the node presents pull request 7 at "Q" as its final result
    Then the presentation is refused with "validation_pending" naming exactly "billing/refund-in-part [unit]"

  @id:expired-are-listed
  Scenario: A judgment that expired in the update and was not recorded again is named
    Given the merge queue brought pull request 7 up to date with "main" at head "Q"
    And "billing/refund-in-part [agent]" holds no result at its fingerprint on "Q"
    When the node presents pull request 7 at "Q" as its final result
    Then the presentation is refused with "validation_pending" naming exactly "billing/refund-in-part [agent]"

  @id:real-conflict-refused-as-before
  Scenario: A conflict in a file that is not derived is refused as before
    Given "main" on the remote and "refunds" each changed ".checks/records/build" in a different way
    And "main" and "refunds" each changed "crates/billing/src/lib.rs" in a different way
    When the node presents pull request 7 as its final result
    Then the presentation is refused with "pr_conflicts"
    And the remote "refunds" and the node's worktree stay at the head the node pushed
