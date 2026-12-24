@spec:branch-update.presented-pr
@decision:derived-files-take-the-base-version
@decision:branch-update-joins-the-ledger
Feature: A presented pull request whose only conflicts are derived files is brought up to date
  A node that presented a pull request conflicting with its base was refused and had to bring
  the base in, resolve every ledger entry by hand and ask for permission to do it. When every
  conflicting file is derived, Alondra brings the branch up to date itself, following the user's
  setting to update a branch with its base (rebase by default, or merge), and refuses that
  presentation only to name the new head: the node presents again at that head, and the spec
  engine lists what really expired, as for any delivery. A conflict in any other file is refused
  as before and the branch is left as the node pushed it. The project here declares
  "format = 2", so ledger entries both sides changed are joined.

  Background:
    Given task "t1" without stages pushed branch "refunds" from its clean worktree and registered it as pull request 7
    And the repository's "alondra.toml" has "format = 2"
    And the spec engine listed nothing to validate on the head the node pushed

  @id:only-ledgers-brought-up-to-date @unit
  Scenario: A presentation whose pull request conflicts only in ledger entries brings it up to date
    Given "main" on the remote changed the ledger entry of the suite "billing/unit" that "refunds" changed too
    When the node presents pull request 7 as its final result
    Then the presentation is refused with "pr_branch_updated"
    And the refusal names the new head of "refunds", says the derived files in conflict were resolved with "main" and asks to present pull request 7 again at that head
    And the remote "refunds" and the node's worktree are at that head
    And the user has no card about the task

  @id:presenting-again-is-delivered @unit
  Scenario: Presenting again at the new head is delivered when nothing expired
    Given pull request 7 was brought up to date with "main" at a new head
    And the ledger entry on the new head holds the fingerprint of the suite's inputs on that head
    When the node presents pull request 7 at that head as its final result
    Then the task is for the user's review with pull request 7 at that head

  @id:joined-entry-that-holds-is-delivered @unit
  Scenario: A joined entry that still holds the branch's fingerprint is not listed again
    Given "main" on the remote recorded the ledger entry of the suite "billing/unit" at a fingerprint of its own
    And the entry the node recorded on "refunds" holds the fingerprint of the suite's inputs on the updated branch
    And pull request 7 was brought up to date with "main" at a new head whose entry joins both versions
    When the node presents pull request 7 at that head as its final result
    Then the task is for the user's review with pull request 7 at that head
    And the node was not asked to validate the suite "billing/unit" again

  @id:expired-are-listed @unit
  Scenario: An entry whose current fingerprint neither side holds is listed for validation
    Given pull request 7 was brought up to date with "main" at a new head
    And neither version of the ledger entry of the suite "billing/unit" holds the fingerprint of the suite's inputs on that head
    When the node presents pull request 7 at that head as its final result
    Then the presentation is refused with "validation_pending" naming exactly the suite "billing/unit"

  @id:real-conflict-refused-as-before @unit
  Scenario: A conflict in a file that is not derived is refused as before
    Given "main" on the remote changed the ledger entry of the suite "billing/unit" that "refunds" changed too
    And "main" and "refunds" each changed "crates/billing/src/lib.rs" in a different way
    When the node presents pull request 7 as its final result
    Then the presentation is refused with "pr_conflicts"
    And the remote "refunds" and the node's worktree stay at the head the node pushed
