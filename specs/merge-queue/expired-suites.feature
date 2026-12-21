@spec:merge-queue.expired-suites
@decision:alondra-merges-through-its-own-queue
Feature: Alondra runs the suites that bringing a pull request up to date expired
  Bringing an accepted pull request up to date can leave a suite whose current fingerprint no
  ledger version holds. Alondra then runs that suite's own command itself, in the task's
  worktree, without waking the node. If it passes, Alondra records its ledger entry, commits only
  that entry, pushes it to the task's branch and merges the pull request at that commit. It runs
  only the suites that expired, never the whole test suite of the repository, and it never
  creates a task. A judgment that expired (whether a test really checks its scenario, a capture)
  still goes back to the node, because someone has to judge it. A suite that fails goes back to
  the node with the end of its output; one that runs out of time goes back naming its limit; one
  that cannot be started goes back naming the program. Alondra runs one suite command at a time,
  as the machine's build queue runs one build at a time anyway.

  Background:
    Given task "t1" delivered pull request 7 from branch "refunds" in its own clean worktree, and the user accepted it
    And the suite "billing/unit" runs "bazelisk test //billing:unit" with a time limit of 30 minutes
    And Alondra brought pull request 7 up to date with "main" at head "H", where no version of the ledger entry of "billing/unit" holds the suite's current fingerprint

  @id:expired-suite-runs-without-the-node @unit
  Scenario: An expired suite that passes is recorded and the pull request is merged without the node
    Given "bazelisk test //billing:unit" exits with status 0
    When Alondra looks at pull request 7 to merge it
    Then Alondra ran "bazelisk test //billing:unit" once, in the task's worktree at head "H"
    And "refunds" is at a commit on top of "H" that changes only the ledger entry of "billing/unit"
    And that entry holds the suite's fingerprint at "H" first
    And pull request 7 is merged at that commit
    And the node got no message and the user got no card

  @id:only-expired-suites-run @unit
  Scenario: Only the suites that expired are run
    Given the ledger entry of the suite "shipping/unit" holds its current fingerprint at "H"
    When Alondra looks at pull request 7 to merge it
    Then the only command Alondra ran is "bazelisk test //billing:unit"
    And no task was created

  @id:shared-command-runs-once @unit
  Scenario: Two expired suites with the same command run it once
    Given the suite "billing/api" also runs "bazelisk test //billing:unit" and expired at "H" too
    When Alondra looks at pull request 7 to merge it
    Then Alondra ran "bazelisk test //billing:unit" once
    And the commit on top of "H" changes exactly the ledger entries of "billing/unit" and "billing/api"

  @id:failed-suite-goes-back @unit
  Scenario: An expired suite that fails goes back to the node with its output
    Given "bazelisk test //billing:unit" exits with status 1 and its output ends with "test refunds::partial failed"
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that the suite "billing/unit" failed after its branch was brought up to date with "main", with the end of its output "test refunds::partial failed"

  @id:timed-out-suite-goes-back @unit
  Scenario: An expired suite that runs out of time is stopped and goes back to the node
    Given "bazelisk test //billing:unit" is still running after 30 minutes
    When Alondra looks at pull request 7 to merge it
    Then the command is stopped at 30 minutes
    And pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that the suite "billing/unit" ran out of its 30 minutes after its branch was brought up to date with "main"

  @id:unstartable-suite-goes-back @unit
  Scenario: An expired suite whose command cannot start goes back to the node
    Given the program "bazelisk" cannot be found in the task's worktree
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that the suite "billing/unit" could not be started, naming "bazelisk"

  @id:expired-judgment-goes-back @unit
  Scenario: An expired judgment goes back to the node after the suites are recorded
    Given the judged scenario "billing.refunds/receipt-capture" holds no verdict at its current fingerprint at "H"
    And "bazelisk test //billing:unit" exits with status 0
    When Alondra looks at pull request 7 to merge it
    Then "refunds" is at a commit on top of "H" that records the suite "billing/unit"
    And pull request 7 is not merged
    And the node is told to judge exactly the scenario "billing.refunds/receipt-capture" again at that commit

  @id:one-suite-command-at-a-time @unit
  Scenario: Suites of two pull requests run one after the other
    Given the user also accepted pull request 8, which changes only "shipping", and the suite "shipping/unit" expired when it was brought up to date
    When Alondra looks at the accepted pull requests to merge them
    Then the command of "shipping/unit" starts only after the command of "billing/unit" ended

  @id:moved-branch-is-not-overwritten @unit
  Scenario: A branch that moved while its suite ran is not overwritten
    Given someone pushed another commit to "refunds" while "bazelisk test //billing:unit" ran
    And "bazelisk test //billing:unit" exits with status 0
    When Alondra pushes the ledger entry
    Then "refunds" stays at the commit someone else pushed
    And pull request 7 is not merged

  @id:restart-during-a-run @unit
  Scenario: A restart while a suite runs runs it again
    Given the daemon stopped while "bazelisk test //billing:unit" ran
    And "bazelisk test //billing:unit" exits with status 0 when run again
    When the daemon starts and looks at pull request 7
    Then Alondra ran "bazelisk test //billing:unit" again at head "H"
    And pull request 7 is merged only at the commit that records the suite "billing/unit"
