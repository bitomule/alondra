@spec:branch-update.presented-pr
@decision:a-pull-request-is-brought-up-to-date-only-to-merge
Feature: A presented pull request is delivered without being brought up to date
  The user decided on 11 December 2026 that Alondra brings a pull request up to date with its
  base only when it is about to merge it. A node that presents a pull request whose only
  conflicts with its base are derived files, or that is only behind its base, delivers it at the
  head it pushed: the spec engine validates that head, and the merge queue brings it up to date
  once, after the user accepts it. When the merge queue sends a pull request back for a judgment
  after bringing it up to date, the node records only the judgments it was told, in a commit of
  ledger entries on top of the head the queue made, and presents at that commit: it is delivered
  when nothing else is listed there, and is told what is listed otherwise. A conflict in any
  other file is refused as before and the branch is left as the node pushed it. Some scenario
  identifiers keep the names they had before this decision, because identifiers never change.

  Background:
    Given task "t1" without stages pushed branch "refunds" from its clean worktree and registered it as pull request 7
    And the repository's "alondra.toml" has "format = 2"
    And the spec engine listed nothing to validate on the head the node pushed

  @id:only-ledgers-brought-up-to-date @unit
  Scenario: A presentation whose pull request conflicts only in ledger entries is delivered at the pushed head
    Given "main" on the remote changed the ledger entry of the suite "billing/unit" that "refunds" changed too
    When the node presents pull request 7 as its final result
    Then the task is for the user's review with pull request 7 at the head the node pushed
    And the remote "refunds" and the node's worktree are at the head the node pushed
    And no branch update is recorded for pull request 7

  @id:behind-delivered-as-is @unit
  Scenario: A presentation whose pull request is only behind its base is delivered at the pushed head
    Given "main" on the remote gained a commit that conflicts with nothing in "refunds"
    When the node presents pull request 7 as its final result
    Then the task is for the user's review with pull request 7 at the head the node pushed
    And no branch update is recorded for pull request 7

  @id:presenting-again-is-delivered @unit
  Scenario: Presenting again after recording the judgment the merge queue asked for is delivered
    Given the merge queue brought pull request 7 up to date with "main" at head "Q" and sent it back to the node to judge the scenario "billing.refunds/receipt-capture" again
    And the node recorded only that judgment, in a commit on top of "Q" that changes only ledger entries, and pushed it as head "R"
    When the node presents pull request 7 at "R" as its final result
    Then the task is for the user's review with pull request 7 at "R"

  @id:recorded-judgment-with-more-listed-refused @unit
  Scenario: Presenting after the asked judgment is refused while anything else is listed
    Given the merge queue brought pull request 7 up to date with "main" at head "Q" and sent it back to the node to judge the scenario "billing.refunds/receipt-capture" again
    And the node recorded only that judgment, in a commit on top of "Q" that changes only ledger entries, and pushed it as head "R"
    And the suite "billing/unit" holds no pass at its current fingerprint at "R"
    When the node presents pull request 7 at "R" as its final result
    Then the presentation is refused with "validation_pending" naming exactly the suite "billing/unit"

  @id:joined-entry-that-holds-is-delivered @unit
  Scenario: A joined entry that still holds the branch's fingerprint is not listed again
    Given "main" on the remote changed the tests of the judged scenario "billing.refunds/receipt-capture" and recorded the ledger entry of the suite "billing/unit" at a fingerprint of its own
    And the merge queue brought pull request 7 up to date with "main" at head "Q", whose entry of "billing/unit" joins both versions
    And the entry the node recorded on "refunds" holds the fingerprint of the suite's inputs at "Q"
    And the merge queue sent pull request 7 back to the node to judge only the scenario "billing.refunds/receipt-capture" again
    And the node recorded only that judgment, in a commit on top of "Q" that changes only ledger entries, and pushed it as head "R"
    When the node presents pull request 7 at "R" as its final result
    Then the task is for the user's review with pull request 7 at "R"
    And the node was never told to validate the suite "billing/unit" again, and it is not listed at "R"

  @id:expired-are-listed @unit
  Scenario: An entry whose current fingerprint neither side holds is listed for validation
    Given the merge queue brought pull request 7 up to date with "main" at a new head
    And neither version of the ledger entry of the judged scenario "billing.refunds/receipt-capture" holds its current fingerprint on that head
    When the node presents pull request 7 at that head as its final result
    Then the presentation is refused with "validation_pending" naming exactly the scenario "billing.refunds/receipt-capture"

  @id:real-conflict-refused-as-before @unit
  Scenario: A conflict in a file that is not derived is refused as before
    Given "main" on the remote changed the ledger entry of the suite "billing/unit" that "refunds" changed too
    And "main" and "refunds" each changed "crates/billing/src/lib.rs" in a different way
    When the node presents pull request 7 as its final result
    Then the presentation is refused with "pr_conflicts"
    And the remote "refunds" and the node's worktree stay at the head the node pushed
