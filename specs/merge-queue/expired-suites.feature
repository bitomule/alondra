@spec:merge-queue.expired-suites
@decision:alondra-merges-through-its-own-queue
Feature: Alondra runs the tests that bringing a pull request up to date expired
  Bringing an accepted pull request up to date can leave a test without a valid result at its
  current fingerprint. Alondra then runs it itself, in the task's worktree at the new head, without
  waking the node, as "alondra spec run" does: only what the ledger lacks for that commit, never the
  whole test suite of the repository. The result goes to "refs/probata/ledger", outside every
  branch, so nothing is committed and the pull request is merged at that same head once "origin"
  holds the results. When the results do not reach "origin", Alondra shares them again without
  running the tests again, and after 6 tries the pull request goes back to the node. A test that
  fails, runs out of time or cannot be run goes back to the node saying why. The time limit is the
  one "specs/probata.toml" gives the runner of the test; the queue adds none of its own. The
  worktree stays while they run, and one released while the task waited is made again to run them;
  without a worktree the tests cannot be run. A judgment or a composition that expired goes back to the node after the tests ran, because someone
  has to judge it. Alondra runs the tests of one pull request at a time and never creates a task.

  Background:
    Given a project whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And "specs/probata.toml" gives the runner of the method "unit" the setting "timeout = '30min'"
    And task "t1" delivered pull request 7 from branch "refunds" in its own clean worktree, and the user accepted it
    And Alondra brought pull request 7 up to date with "main" at head "H", where "billing/refund-in-part [unit]" holds no result at its fingerprint

  @id:expired-suite-runs-without-the-node @unit
  Scenario: An expired test that passes lets the pull request merge without the node
    Given the test of "billing/refund-in-part [unit]" passes at "H"
    When Alondra looks at pull request 7 to merge it
    Then "refs/probata/ledger" of "origin" holds "met" for "billing/refund-in-part [unit]" at its fingerprint on "H"
    And pull request 7 is merged at "H", with no commit after it
    And the node got no message and the user got no card

  @id:only-expired-suites-run @unit
  Scenario: Only what the ledger lacks for that commit is run
    Given "shipping/label-carries-address [unit]" holds a pass at its fingerprint on "H" that another task recorded
    When Alondra looks at pull request 7 to merge it
    Then the only check the runner of "unit" was asked to run is "billing/refund-in-part [unit]"
    And no task was created

  @id:failed-suite-goes-back @unit
  Scenario: An expired test that fails goes back to the node with what its runner said
    Given the test of "billing/refund-in-part [unit]" fails at "H" and its runner gives the detail "refunds::partial failed"
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that "billing/refund-in-part [unit]" failed after its branch was brought up to date with "main", with the detail "refunds::partial failed"

  @id:timed-out-suite-goes-back @unit
  Scenario: An expired test that runs out of time is stopped and goes back to the node
    Given the runner of "unit" is still running the test after its 30 minutes
    When Alondra looks at pull request 7 to merge it
    Then the runner is stopped
    And pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that the tests of the method "unit" ran out of their time limit after its branch was brought up to date with "main"

  @id:unstartable-suite-goes-back @unit
  Scenario: An expired test whose runner cannot start goes back to the node
    Given the program of the runner of "unit" does not exist in the task's worktree
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that the tests of the method "unit" could not be run, naming that program

  @id:released-worktree-is-made-again-to-run-them @unit
  Scenario: A worktree released before its expired tests ran is made again to run them
    Given the worktree of "t1" was released while idle after pull request 7 was brought up to date
    And the test of "billing/refund-in-part [unit]" passes at "H"
    When Alondra looks at pull request 7 to merge it
    Then the worktree of "t1" exists again at the same path before the test runs in it
    And pull request 7 is merged at "H" only after "origin" holds that pass
    And the node got no message

  @id:no-worktree-goes-back @unit
  Scenario: Expired tests with no worktree to run in go back to the node
    Given the worktree of "t1" was released while idle after pull request 7 was brought up to date, and it cannot be made again
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that the tests could not be run because the task has no worktree

  @id:expired-judgment-goes-back @unit
  Scenario Outline: What someone has to judge goes back to the node after the tests ran
    Given <check> holds no result at its fingerprint on "H"
    And the test of "billing/refund-in-part [unit]" passes at "H"
    When Alondra looks at pull request 7 to merge it
    Then "billing/refund-in-part [unit]" holds a pass at "H"
    And pull request 7 is not merged
    And the node is told to validate exactly <named> again at "H", and that there is nothing to commit

    Examples:
      | check                                                      | named                             |
      | the judgment of an agent "billing/refund-in-part [review]" | "billing/refund-in-part [review]" |
      | the judgment of a person "billing/refund-screen [look]"    | "billing/refund-screen [look]"    |
      | the composition of the parent rule "billing/refunds"       | "billing/refunds"                 |

  @id:results-reach-origin-later @unit
  Scenario: Results that did not reach origin are shared again without running the tests again
    Given the test of "billing/refund-in-part [unit]" passed at "H" and the push of "refs/probata/ledger" failed
    And pull request 7 was not merged and the node got no message
    When "origin" takes the ledger again and Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at "H"
    And the test of "billing/refund-in-part [unit]" ran once

  @id:results-never-reach-origin @unit
  Scenario: Results that never reach origin send the pull request back to the node
    Given the test of "billing/refund-in-part [unit]" passed at "H"
    When the push of "refs/probata/ledger" fails 6 times in a row
    Then pull request 7 is not merged
    And the node is told that the result of "billing/refund-in-part [unit]" did not reach "origin" and why

  @id:one-suite-command-at-a-time @unit
  Scenario: The tests of two pull requests run one after the other
    Given the user also accepted pull request 8, which changes only "shipping", and "shipping/label-carries-address [unit]" expired when it was brought up to date
    When Alondra looks at the accepted pull requests to merge them
    Then the tests of pull request 8 start only after those of pull request 7 ended

  @id:moved-branch-is-not-overwritten @unit
  Scenario: A branch that moved while its tests ran is not merged nor overwritten
    Given someone pushed another commit to "refunds" while the test of "billing/refund-in-part [unit]" ran
    When that test passes and Alondra looks at pull request 7
    Then "refunds" stays at the commit someone else pushed
    And pull request 7 is not merged

  @id:restart-during-a-run @unit
  Scenario: A restart while a test runs runs it again
    Given the daemon stopped while the test of "billing/refund-in-part [unit]" ran
    And that test passes when it is run again
    When the daemon starts and looks at pull request 7
    Then Alondra ran the test again at head "H"
    And pull request 7 is merged at "H" only after "origin" holds that pass
