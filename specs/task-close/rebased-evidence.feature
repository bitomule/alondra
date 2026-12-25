@spec:task-close.rebased-evidence
@decision:branch-update/a-pull-request-is-brought-up-to-date-only-to-merge
Feature: A commit cited as evidence still counts after its branch was replayed
  A final result marks each point of the approved plan with evidence, often a commit of the
  branch. Bringing a branch up to date by replaying its commits on the base gives each commit a
  new hash, so a commit cited before the update is no longer in the branch's history although
  its change is. A cited commit counts when the branch holds it or holds a commit with the same
  change. A commit whose change the branch does not hold is refused as before.

  Background:
    Given task "t1" has its own worktree on branch "refunds" and an approved plan with point 1
    And commit "A" changed "src/refunds.rs" on "refunds"

  @id:same-change-under-another-hash-counts @unit
  Scenario: A commit replayed under another hash still counts
    Given "refunds" was replayed on "main", so it holds commit "B" with the same change as "A" and no longer holds "A"
    When the node delivers its final result citing commit "A" for point 1
    Then the final result is accepted with commit "A" as the evidence of point 1

  @id:commit-in-the-branch-counts @unit
  Scenario: A commit the branch holds counts
    When the node delivers its final result citing commit "A" for point 1
    Then the final result is accepted with commit "A" as the evidence of point 1

  @id:change-not-in-the-branch-is-refused @unit
  Scenario: A commit whose change the branch does not hold is refused
    Given commit "C" changed "src/invoices.rs" on another branch and "refunds" holds no commit with its change
    When the node delivers its final result citing commit "C" for point 1
    Then the final result is refused with "evidence_commit_not_in_work" naming commit "C" and point 1

  @id:unknown-commit-is-refused @unit
  Scenario: A commit the repository does not know is refused
    When the node delivers its final result citing commit "0000000000000000000000000000000000000001" for point 1
    Then the final result is refused with "evidence_commit_not_in_work" naming that commit and point 1
