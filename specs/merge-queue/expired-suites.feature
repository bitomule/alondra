@spec:merge-queue.expired-suites
@decision:a-merge-that-skips-the-update-is-validated-first @bazel
Feature: Alondra runs the tests that bringing a pull request up to date expired
  Bringing an accepted pull request up to date can leave a test without a valid result at its
  current fingerprint. Alondra then runs it itself, in the task's worktree at the new head, without
  waking the node, as "alondra spec run" does: only what the ledger lacks for that commit. Since
  Probata 0.14 that is one run of every test of the project at the content of the commit, in which
  Bazel repeats only the targets whose inputs changed. The result goes to "refs/probata/ledger", outside every
  branch, so nothing is committed and the pull request is merged at that same head once "origin"
  holds the results. When the results do not reach "origin", Alondra shares them again without
  running the tests again, and after 6 tries the pull request goes back to the node. A test that
  fails or runs out of time goes back to the node at once, saying why. When a runner ends without a
  result for its tests, as when Bazel is cut while it closes, nothing says that the code is wrong:
  the acceptance stands and Alondra runs again what still lacks a result, up to 3 runs in all at the
  same head, one right after the other, and only then sends the pull request back with the last
  reason. A build that does not compile leaves no result either, so it goes back after the third
  run. The runs are counted in memory: a restart of the daemon starts the count again. The time
  limit is the one "specs/probata.toml" gives the runner of the test; the queue adds none of its own. The
  worktree stays while they run, and one released while the task waited is made again to run them;
  without a worktree the tests cannot be run. A judgment that expired goes back to the node at once,
  because someone has to judge it: whoever takes the work runs the tests left too, so the pull request
  never waits for a run with nobody on what only an agent can do. Alondra runs the tests of one pull request at a time and never creates a task.

  Background:
    Given a project whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And "specs/probata.toml" gives the runner "unit" the setting "timeout = '30min'"
    And task "t1" delivered pull request 7 from branch "refunds" in its own clean worktree, and the user accepted it
    And Alondra brought pull request 7 up to date with "main" at head "H", where "billing/refund-in-part [unit]" holds no result at its fingerprint

  @id:expired-suite-runs-without-the-node
  Scenario: An expired test that passes lets the pull request merge without the node
    Given the test of "billing/refund-in-part [unit]" passes at "H"
    When Alondra looks at pull request 7 to merge it
    Then "refs/probata/ledger" of "origin" holds "met" for "billing/refund-in-part [unit]" at its fingerprint on "H"
    And pull request 7 is merged at "H", with no commit after it
    And the node got no message and the user got no card

  @id:only-expired-suites-run
  Scenario: Every test runs together once, and a content with a green run runs nothing
    Given "shipping/label-carries-address [unit]" holds a pass that another task recorded at an earlier content
    When Alondra looks at pull request 7 to merge it
    Then the runner of "unit" is asked for "billing/refund-in-part [unit]" and "shipping/label-carries-address [unit]" together, in one run
    And once that run is green at the content of "H", looking again runs nothing
    And no task was created

  @id:failed-suite-goes-back
  Scenario: An expired test that fails goes back to the node with what its runner said
    Given the test of "billing/refund-in-part [unit]" fails at "H" and its runner gives the detail "refunds::partial failed"
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that "billing/refund-in-part [unit]" failed after its branch was brought up to date with "main", with the detail "refunds::partial failed"

  @id:a-failing-test-no-rule-cites-goes-back
  Scenario: A test no rule cites that fails in the complete run goes back to the node
    Given the test target "//crates/billing:billing_test", which no rule cites, fails at "H" in the run of every test
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that "//crates/billing:billing_test" failed, and it is not run again as a run without a result

  @id:timed-out-suite-goes-back
  Scenario: An expired test that runs out of time is stopped and goes back to the node
    Given the runner of "unit" is still running the test after its 30 minutes
    When Alondra looks at pull request 7 to merge it
    Then the runner is stopped
    And pull request 7 is not merged and "refunds" stays at "H"
    And the node is told that the tests of the runner "unit" ran out of their time limit after its branch was brought up to date with "main"

  Scenario: A run cut without a result is run again and the pull request merges
    Given the runner of "unit" ends the first run at "H" with the error "Bazel reported its end but did not exit within 60s: cut, nothing recorded" and no result
    And the test of "billing/refund-in-part [unit]" passes in the second run
    When Alondra looks at pull request 7 to merge it
    Then the runner of "unit" ran the test twice at "H"
    And pull request 7 is merged at "H" with the acceptance the user gave once
    And the node got no message and the user got no card
    And the daemon's log has one line that names pull request 7, "try 1 of 3" and that error

  @id:unstartable-suite-goes-back
  Scenario Outline: An expired test left without a result by 3 runs goes back to the node
    Given <problem> in every run at "H"
    When Alondra looks at pull request 7 to merge it
    Then the tests were run 3 times at "H"
    And pull request 7 is not merged and "refunds" stays at "H"
    And the node is told once that the tests of the runner "unit" could not be run after 3 tries, with <reason>

    Examples:
      | problem                                                                                  | reason                                                         |
      | the program of the runner of "unit" does not exist                                       | the name of that program                                       |
      | the runner of "unit" ends with the error "Bazel reported its end but did not exit within 60s" | "Bazel reported its end but did not exit within 60s"      |

  Scenario: A test that fails beside one left without a result goes back at once
    Given the test of "billing/refund-in-part [unit]" fails at "H"
    And the runner "slow" of another expired test ends the same run without a result
    When Alondra looks at pull request 7 to merge it
    Then the tests were run once at "H"
    And the node is told that "billing/refund-in-part [unit]" failed and that the tests of the runner "slow" could not be run

  Scenario: Tests the repository's Bazel runner stops at their time limit go back at once
    Given the Bazel runner of the repository ends a run with the error "the tests ran more than 1800s after Bazel started (queue wait not counted): cut, nothing recorded"
    When Alondra looks at pull request 7 to merge it
    Then the tests were run once at "H"
    And the node is told that they ran out of their time limit

  @id:released-worktree-is-made-again-to-run-them
  Scenario: A worktree released before its expired tests ran is made again to run them
    Given the worktree of "t1" was released while idle after pull request 7 was brought up to date
    And the test of "billing/refund-in-part [unit]" passes at "H"
    When Alondra looks at pull request 7 to merge it
    Then the worktree of "t1" exists again at the same path before the test runs in it
    And pull request 7 is merged at "H" only after "origin" holds that pass
    And the node got no message

  @id:no-worktree-goes-back
  Scenario: Expired tests with no worktree to run in go back to the node
    Given the worktree of "t1" was released while idle after pull request 7 was brought up to date, and it cannot be made again
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that the tests could not be run because the task has no worktree

  @id:expired-judgment-goes-back
  Scenario Outline: What someone has to judge goes back to the node at once
    Given <check> holds no result at its fingerprint on "H" either
    When Alondra looks at pull request 7 to merge it
    Then Alondra runs no test at "H"
    And pull request 7 is not merged
    And the node is told to run what is left with "spec_run", to validate exactly <named> again at "H", and that there is nothing to commit

    Examples:
      | check                                                      | named                             |
      | the judgment of an agent "billing/refund-in-part [agent]" | "billing/refund-in-part [agent]" |
      | the judgment of a person "billing/refund-screen [capture]"    | "billing/refund-screen [capture]"    |

  @id:judgment-found-after-the-tests-goes-back
  Scenario: A judgment that is listed only once the tests ran goes back to the node
    Given the test of "billing/refund-in-part [unit]" passes at "H" and only then "billing/refund-in-part [agent]" is listed without a result
    When Alondra looks at pull request 7 to merge it
    Then the test ran once at "H" and pull request 7 is not merged
    And the node is told to validate exactly "billing/refund-in-part [agent]" again at "H", and that there is nothing to commit

  @id:results-reach-origin-later
  Scenario: Results that did not reach origin are shared again without running the tests again
    Given the test of "billing/refund-in-part [unit]" passed at "H" and the push of "refs/probata/ledger" failed
    And pull request 7 was not merged and the node got no message
    When "origin" takes the ledger again and Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at "H"
    And the test of "billing/refund-in-part [unit]" ran once

  @id:results-never-reach-origin
  Scenario: Results that never reach origin send the pull request back to the node
    Given the test of "billing/refund-in-part [unit]" passed at "H"
    When the push of "refs/probata/ledger" fails 6 times in a row
    Then pull request 7 is not merged
    And the node is told that the result of "billing/refund-in-part [unit]" did not reach "origin" and why

  @id:one-suite-command-at-a-time
  Scenario: The tests of two pull requests run one after the other
    Given the user also accepted pull request 8, which changes only "shipping", as a commit "main" gained does, and "shipping/label-carries-address [unit]" expired when it was brought up to date
    When Alondra looks at the accepted pull requests to merge them
    Then the tests of pull request 8 start only after those of pull request 7 ended

  @id:moved-branch-is-not-overwritten
  Scenario: A branch that moved while its tests ran is not merged nor overwritten
    Given someone pushed another commit to "refunds" while the test of "billing/refund-in-part [unit]" ran
    When that test passes and Alondra looks at pull request 7
    Then "refunds" stays at the commit someone else pushed
    And pull request 7 is not merged

  Scenario: A restart starts the count of runs again
    Given the runner of "unit" ended 2 runs at "H" without a result before the daemon stopped
    And it ends every later run at "H" without a result too
    When the daemon starts and looks at pull request 7
    Then the runner of "unit" runs the test 3 more times at "H"
    And only then does pull request 7 go back to the node, once

  @id:restart-during-a-run
  Scenario: A restart while a test runs runs it again
    Given the daemon stopped while the test of "billing/refund-in-part [unit]" ran
    And that test passes when it is run again
    When the daemon starts and looks at pull request 7
    Then Alondra ran the test again at head "H"
    And pull request 7 is merged at "H" only after "origin" holds that pass
