@spec:spec-engine.opt-in-tests
@decision:every-test-runs-in-a-suite
Feature: A test the default run leaves out must run in some suite
  A build tool can leave tests out of its default run (Bazel skips the targets tagged "manual" in
  "//..."). Such a test runs only when something names it, so a test no suite names never runs
  before a merge. A project lists those tests in one committed file, named by
  "[specs] opt_in_tests" in "alondra.toml": one test per line, blank lines and lines starting with
  "#" ignored. Each listed test must appear, exactly as written, as an argument of the "run" of at
  least one suite of some component. A listed test that no suite runs is a problem, so
  "alondra spec validate" reports the project unreadable and exits 2, and the repository's own
  check of its specs, which runs in continuous integration, fails. The engine reads the list; it
  never asks the build tool which tests it leaves out: the project keeps the list in step with its
  build.

  @id:reads-the-list-setting
  Scenario: The setting names the list
    Given an "alondra.toml" with "format = 1", "[specs] enabled = true" and "opt_in_tests = 'tools/tests/manual_tests.txt'"
    When the settings are read
    Then the opt-in list is "tools/tests/manual_tests.txt"

  @id:no-setting-no-check
  Scenario: A project without the setting
    Given an "alondra.toml" that does not set "opt_in_tests"
    When the project is loaded
    Then it reports no problem about tests left out of the default run

  @id:listed-test-in-a-suite-is-clean
  Scenario: Every listed test runs in a suite
    Given the opt-in list holds "//tests/native/claude:accounts_test" and "# a comment" and a blank line
    And the suite "legacy/opt-in" runs "bazelisk", "test", "//tests/native/claude:accounts_test"
    When the project is loaded
    Then it reports no problem about tests left out of the default run

  @id:listed-test-in-no-suite-is-a-problem
  Scenario: A listed test that no suite runs
    Given the opt-in list holds "//tools:example_test" at line 4
    And no suite of any component has "//tools:example_test" among the arguments of its "run"
    When the project is loaded
    Then it reports the problem "opt_in_test_in_no_suite" at line 4 of "tools/tests/manual_tests.txt" with the message "//tools:example_test is left out of the default run and no suite runs it"
    And "alondra spec validate" exits 2

  @id:a-pattern-does-not-count
  Scenario: A suite argument that only contains the name does not count
    Given the opt-in list holds "//tools:example_test"
    And the only suite that mentions it runs "bazelisk", "test", "//tools:example_test_extra"
    When the project is loaded
    Then it reports the problem "opt_in_test_in_no_suite" for "//tools:example_test"

  @id:every-missing-test-is-named
  Scenario: Two listed tests in no suite
    Given the opt-in list holds "//a:one_test" at line 1 and "//b:two_test" at line 2, and no suite runs either
    When the project is loaded
    Then it reports two "opt_in_test_in_no_suite" problems, at lines 1 and 2, in that order

  @id:missing-list-is-a-problem
  Scenario: The named list does not exist
    Given an "alondra.toml" whose "opt_in_tests" is "tools/tests/manual_tests.txt" and no such file
    When the project is loaded
    Then it reports the problem "unreadable" naming "tools/tests/manual_tests.txt"

  @id:list-outside-repository-is-a-problem
  Scenario: A list outside the repository
    Given an "alondra.toml" whose "opt_in_tests" is "../manual_tests.txt"
    When the settings are read
    Then reading fails with "path_outside_repository" naming "alondra.toml" and the line of "opt_in_tests"

  @id:repository-check-fails
  Scenario: The repository's check fails on a test no suite runs
    Given this repository's specs where the opt-in list names a test that no suite runs
    When the repository's check runs
    Then it fails naming that test and "opt_in_test_in_no_suite"
